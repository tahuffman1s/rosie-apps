//! The feed discoverer: from what a person types (a site, a page, a feed address) to the
//! feeds that are there.
//!
//! In order, stopping as soon as there is something to show:
//!
//! 1. The address itself is a feed: that is the answer.
//! 2. Sites with a known feed address that their pages do not advertise ([`known_site`]).
//! 3. The page says where its feeds are: `<link rel="alternate" type="application/rss+xml">`
//!    and friends in the HTML ([`links_in_page`]).
//! 4. Links in the page that look like a feed (`<a href="/rss.xml">`).
//! 5. The places feeds usually live (`/feed`, `/rss.xml`, `/atom.xml`, ...), next to the page
//!    and at the top of the site ([`guesses`]).
//!
//! Every candidate is fetched and parsed before it is shown, so the list only holds feeds
//! that work, with their real titles. Requests are bounded ([`MAX_CHECKS`], [`MAX_GUESSES`]).

use crate::feed::{self, ParsedFeed};
use crate::markup::{self, attr, Token};
use crate::net::{self, NetError, Response, Transport, MAX_FEED};
use crate::text::squash;
use crate::url::{self, Url};

/// Most advertised or linked candidates fetched for one search.
pub const MAX_CHECKS: usize = 8;
/// Most guessed addresses tried for one search.
pub const MAX_GUESSES: usize = 12;
/// Most feeds shown for one search.
pub const MAX_FOUND: usize = 12;

/// How a candidate was found (best first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// The address typed is the feed.
    Direct,
    /// A rule for a known site.
    KnownSite,
    /// `<link rel="alternate">` in the page.
    LinkTag,
    /// A link in the page that looks like a feed.
    Anchor,
    /// A usual feed address that answered.
    Guess,
}

/// An address that may be a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub url: String,
    pub source: Source,
}

/// A feed that was fetched and parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Where the feed is (after redirects).
    pub url: String,
    pub source: Source,
    pub feed: ParsedFeed,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl Found {
    /// The feed's title, or its host when it has none.
    pub fn title(&self) -> String {
        if self.feed.title.is_empty() {
            url::host_of(&self.url)
        } else {
            self.feed.title.clone()
        }
    }
    /// The newest article's time.
    pub fn latest(&self) -> Option<i64> {
        self.feed.entries.iter().filter_map(|e| e.published).max()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscoverError {
    /// What was typed cannot be an address.
    BadAddress,
    /// The page could not be fetched and nothing else was found.
    Net(NetError),
}

impl DiscoverError {
    pub fn message(&self) -> String {
        match self {
            DiscoverError::BadAddress => "That does not look like a site address. Type one like example.com, or paste the address of a feed.".into(),
            DiscoverError::Net(e) => e.message(),
        }
    }
}

/// MIME types that mean "this link is a feed".
fn is_feed_type(t: &str) -> bool {
    let t = t.trim().to_ascii_lowercase();
    let t = t.split(';').next().unwrap_or("").trim();
    matches!(
        t,
        "application/rss+xml"
            | "application/atom+xml"
            | "application/feed+json"
            | "application/rdf+xml"
            | "text/rss+xml"
            | "text/atom+xml"
    )
}

/// Whether the path of a link looks like a feed's.
fn looks_like_feed_url(u: &Url) -> bool {
    let p = u.path.to_ascii_lowercase();
    let q = u.query.as_deref().unwrap_or("").to_ascii_lowercase();
    let last = p.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let stem = last.split('.').next().unwrap_or("");
    let ext = last.rsplit_once('.').map_or("", |(_, e)| e);
    let ext = if last.contains('.') { ext } else { "" };
    matches!(ext, "rss" | "atom" | "rdf")
        || (matches!(ext, "xml" | "json" | "")
            && matches!(stem, "feed" | "feeds" | "rss" | "rss2" | "atom"))
        || (stem == "index" && ext == "xml")
        || p.contains("/feed/")
        || p.contains("/feeds/")
        || p.contains("/rss/")
        || q.contains("format=rss")
        || q.contains("format=atom")
        || q.contains("feed=rss")
        || q.contains("feed=atom")
        || q.contains("type=rss")
        || q.contains("alt=rss")
}

/// The feeds a page advertises or links to, in page order: `<link rel="alternate">` with a
/// feed type first ([`Source::LinkTag`]), then `<a>` links that look like feeds
/// ([`Source::Anchor`], same site only). `page_url` is where the page came from; a
/// `<base href>` in the page replaces it for relative links.
pub fn links_in_page(html: &str, page_url: &str) -> Vec<Candidate> {
    let Some(page) = Url::parse(page_url) else {
        return Vec::new();
    };
    let mut base = page.clone();
    let (mut tags, mut anchors): (Vec<Candidate>, Vec<Candidate>) = (Vec::new(), Vec::new());
    let push = |list: &mut Vec<Candidate>, url: Url, source: Source| {
        let url = url.to_string();
        if !list.iter().any(|c| c.url == url) {
            list.push(Candidate { url, source });
        }
    };
    for t in markup::html(html) {
        let Token::Open { name, attrs, .. } = t else {
            continue;
        };
        match name.as_str() {
            "base" => {
                if let Some(b) = attr(&attrs, "href").and_then(|h| page.join(h)) {
                    base = b;
                }
            }
            "link" => {
                let rel = attr(&attrs, "rel").unwrap_or("").to_ascii_lowercase();
                let is_alt = rel
                    .split_whitespace()
                    .any(|r| r == "alternate" || r == "feed");
                if is_alt && is_feed_type(attr(&attrs, "type").unwrap_or(""))
                    || rel.split_whitespace().any(|r| r == "feed")
                {
                    if let Some(u) = attr(&attrs, "href").and_then(|h| base.join(h)) {
                        push(&mut tags, u, Source::LinkTag);
                    }
                }
            }
            "a" => {
                if anchors.len() >= 2 * MAX_CHECKS {
                    continue;
                }
                let Some(u) = attr(&attrs, "href").and_then(|h| base.join(h)) else {
                    continue;
                };
                let same_site =
                    u.host().trim_start_matches("www.") == page.host().trim_start_matches("www.");
                let typed = is_feed_type(attr(&attrs, "type").unwrap_or(""));
                if typed || (same_site && looks_like_feed_url(&u)) {
                    push(&mut anchors, u, Source::Anchor);
                }
            }
            _ => {}
        }
    }
    anchors.retain(|a| !tags.iter().any(|t| t.url == a.url));
    tags.extend(anchors);
    tags
}

/// Feed addresses of sites that have them at a known place but do not always say so in the
/// page. These are tried like any other candidate, so a rule that no longer holds costs one
/// request and shows nothing.
pub fn known_site(u: &Url) -> Vec<Candidate> {
    let host = u
        .host()
        .trim_start_matches("www.")
        .trim_start_matches("old.")
        .trim_start_matches("m.");
    let segs: Vec<&str> = u.path.split('/').filter(|s| !s.is_empty()).collect();
    let query = |key: &str| -> Option<&str> {
        u.query
            .as_deref()?
            .split('&')
            .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
    };
    let mut out: Vec<String> = Vec::new();
    match (host, segs.as_slice()) {
        ("youtube.com", ["channel", id, ..]) => out.push(format!(
            "https://www.youtube.com/feeds/videos.xml?channel_id={id}"
        )),
        ("youtube.com", ["playlist"]) => {
            if let Some(list) = query("list") {
                out.push(format!(
                    "https://www.youtube.com/feeds/videos.xml?playlist_id={list}"
                ));
            }
        }
        ("reddit.com", ["r", sub, ..]) => out.push(format!("https://www.reddit.com/r/{sub}/.rss")),
        ("reddit.com", ["user" | "u", user, ..]) => {
            out.push(format!("https://www.reddit.com/user/{user}/.rss"))
        }
        ("github.com", [owner, repo, ..])
            if !matches!(*owner, "orgs" | "topics" | "features" | "about") =>
        {
            out.push(format!("https://github.com/{owner}/{repo}/releases.atom"));
            out.push(format!("https://github.com/{owner}/{repo}/commits.atom"));
            out.push(format!("https://github.com/{owner}/{repo}/tags.atom"));
        }
        ("github.com", [user]) => out.push(format!("https://github.com/{user}.atom")),
        ("gitlab.com", [owner, repo, ..]) => {
            // Groups nest: everything before "/-/" is the project path.
            let path = u.path.split("/-/").next().unwrap_or("").trim_matches('/');
            let path = if path.is_empty() {
                format!("{owner}/{repo}")
            } else {
                path.to_string()
            };
            out.push(format!("https://gitlab.com/{path}/-/releases.atom"));
            out.push(format!("https://gitlab.com/{path}/-/tags?format=atom"));
        }
        ("medium.com", [first, ..]) => out.push(format!("https://medium.com/feed/{first}")),
        ("bsky.app", ["profile", who, ..]) => {
            out.push(format!("https://bsky.app/profile/{who}/rss"))
        }
        ("news.ycombinator.com", _) => out.push("https://news.ycombinator.com/rss".into()),
        _ => {}
    }
    let origin = u.origin();
    if host.ends_with(".substack.com") || host.ends_with(".wordpress.com") {
        out.push(format!("{origin}/feed"));
    } else if host.ends_with(".tumblr.com") {
        out.push(format!("{origin}/rss"));
    } else if host.ends_with(".blogspot.com") {
        out.push(format!("{origin}/feeds/posts/default"));
    } else if host.ends_with(".medium.com") {
        out.push(format!("{origin}/feed"));
    }
    // Mastodon and other fediverse profiles: /@user has /@user.rss.
    if let [who] = segs.as_slice() {
        if who.starts_with('@') && who.len() > 1 && !who.ends_with(".rss") && host != "medium.com" {
            out.push(format!("{origin}/{who}.rss"));
        }
    }
    out.into_iter()
        .map(|url| Candidate {
            url,
            source: Source::KnownSite,
        })
        .collect()
}

/// The names feeds usually have, most common first.
const USUAL: [&str; 9] = [
    "feed",
    "rss.xml",
    "atom.xml",
    "feed.xml",
    "index.xml",
    "rss",
    "feed/",
    "feeds/posts/default",
    "feed.json",
];

/// Usual feed addresses for a page: next to the page's own folder first (a blog under
/// `/blog/`), then at the top of the site. At most [`MAX_GUESSES`].
pub fn guesses(u: &Url) -> Vec<Candidate> {
    let origin = u.origin();
    let mut dirs: Vec<String> = Vec::new();
    // "/blog/post" -> "/blog/"; "/blog/" and "/blog" (no dot: a folder) -> "/blog/".
    let last = u.path.rsplit('/').next().unwrap_or("");
    let folder = if u.path.ends_with('/') || last.contains('.') {
        u.path[..u.path.rfind('/').map_or(0, |i| i + 1)].to_string()
    } else {
        format!("{}/", u.path)
    };
    if folder != "/" && folder.matches('/').count() <= 3 {
        dirs.push(folder);
    }
    dirs.push("/".into());
    let mut out: Vec<Candidate> = Vec::new();
    for (di, dir) in dirs.iter().enumerate() {
        // The page's folder gets the four likeliest names; the site root all of them.
        let names = if di + 1 < dirs.len() {
            &USUAL[..4]
        } else {
            &USUAL[..]
        };
        for name in names {
            let url = format!("{origin}{dir}{name}");
            if out.len() < MAX_GUESSES && !out.iter().any(|c| c.url == url) {
                out.push(Candidate {
                    url,
                    source: Source::Guess,
                });
            }
        }
    }
    out
}

/// Fetch `url` and parse it as a feed. `Ok(None)`: it answered but is not a feed.
fn check(t: &dyn Transport, url: &str, source: Source) -> Result<Option<Found>, NetError> {
    let resp = net::get(t, url, MAX_FEED)?;
    Ok(found_in(&resp, source))
}

fn found_in(resp: &Response, source: Source) -> Option<Found> {
    let text = resp.text();
    if !feed::looks_like_feed(&text) {
        return None;
    }
    let feed = feed::parse(&text, &resp.url).ok()?;
    Some(Found {
        url: resp.url.clone(),
        source,
        feed,
        etag: resp.etag.clone(),
        last_modified: resp.last_modified.clone(),
    })
}

/// Two addresses for one feed (`/feed` and `/feed/`, or a redirect): same format, title and
/// newest article.
fn same_feed(a: &Found, b: &Found) -> bool {
    a.url == b.url
        || (a.feed.format == b.feed.format
            && a.feed.title == b.feed.title
            && a.feed.entries.len() == b.feed.entries.len()
            && a.feed.entries.first().map(|e| &e.id) == b.feed.entries.first().map(|e| &e.id))
}

/// Find the feeds behind `input` (see the module text). `progress` is told what is being
/// done, for the screen. An empty list means the site answered and has no feed we can find.
pub fn discover(
    t: &dyn Transport,
    input: &str,
    progress: &dyn Fn(String),
) -> Result<Vec<Found>, DiscoverError> {
    let typed = url::from_input(input).ok_or(DiscoverError::BadAddress)?;
    let had_scheme = input.contains("://");
    let host = typed.host().trim_start_matches("www.").to_string();
    let mut found: Vec<Found> = Vec::new();
    let mut tried: Vec<String> = Vec::new();
    let add = |found: &mut Vec<Found>, f: Found| {
        if found.len() < MAX_FOUND && !found.iter().any(|g| same_feed(g, &f)) {
            found.push(f);
        }
    };

    // 1. The address itself.
    progress(format!("Looking at {host}\u{2026}"));
    let mut page_url = typed.clone();
    let mut first = net::get(t, &typed.to_string(), MAX_FEED);
    if matches!(
        first,
        Err(NetError::Offline | NetError::Tls(_) | NetError::Timeout)
    ) && !had_scheme
    {
        // Typed without a scheme and https did not work: some old sites only speak http.
        let plain = Url {
            scheme: "http".into(),
            ..typed.clone()
        };
        if let Ok(r) = net::get(t, &plain.to_string(), MAX_FEED) {
            page_url = plain;
            first = Ok(r);
        }
    }
    tried.push(typed.to_string());
    let mut candidates: Vec<Candidate> = Vec::new();
    let page_error = match &first {
        Ok(resp) => {
            if let Some(f) = found_in(resp, Source::Direct) {
                return Ok(vec![f]);
            }
            if let Some(u) = Url::parse(&resp.url) {
                page_url = u; // after redirects (example.com -> www.example.com/en/)
            }
            None
        }
        Err(e) => Some(e.clone()),
    };

    // 2. Known sites, 3. what the page advertises, 4. links that look like feeds.
    candidates.extend(known_site(&typed));
    if page_url != typed {
        candidates.extend(known_site(&page_url));
    }
    if let Ok(resp) = &first {
        candidates.extend(links_in_page(&resp.text(), &page_url.to_string()));
    }
    candidates.sort_by_key(|c| c.source);
    let mut checks = 0;
    let total = candidates
        .iter()
        .filter(|c| !tried.contains(&c.url))
        .count()
        .min(MAX_CHECKS);
    let mut last_error = None;
    for c in candidates {
        if checks >= MAX_CHECKS || tried.contains(&c.url) {
            continue;
        }
        // Enough advertised feeds: do not also chase look-alike links.
        if c.source == Source::Anchor && found.len() >= 3 {
            break;
        }
        checks += 1;
        tried.push(c.url.clone());
        progress(format!("Checking feed {checks} of {total}\u{2026}"));
        match check(t, &c.url, c.source) {
            Ok(Some(f)) => add(&mut found, f),
            Ok(None) => {}
            Err(e) => last_error = Some(e),
        }
    }

    // 5. The usual places, only when nothing was found, and not when the site is unreachable.
    let reachable = !matches!(
        page_error,
        Some(NetError::Offline | NetError::ClockNotSet | NetError::Timeout | NetError::Tls(_))
    );
    if found.is_empty() && reachable {
        progress(format!("Trying the usual feed addresses on {host}\u{2026}"));
        for c in guesses(&page_url) {
            if tried.contains(&c.url) {
                continue;
            }
            tried.push(c.url.clone());
            match check(t, &c.url, c.source) {
                Ok(Some(f)) => {
                    add(&mut found, f);
                    break;
                }
                Ok(None) | Err(NetError::Http(_)) => {}
                // The connection itself fails: stop asking.
                Err(e) => {
                    last_error = Some(e);
                    break;
                }
            }
        }
    }

    if found.is_empty() {
        if let Some(e) = page_error {
            return Err(DiscoverError::Net(e));
        }
        if let Some(e @ (NetError::Offline | NetError::Timeout | NetError::ClockNotSet)) =
            last_error
        {
            return Err(DiscoverError::Net(e));
        }
    }
    Ok(found)
}

/// The `<title>` of a page (plain text), or "".
pub fn page_title(html: &str) -> String {
    let mut inside = false;
    let mut out = String::new();
    for t in markup::html(html) {
        match t {
            Token::Open { name, .. } if name == "title" => inside = true,
            Token::Close { name } if name == "title" => break,
            Token::Open { name, .. } if name == "body" => break,
            Token::Text(t) if inside => out.push_str(&t),
            _ => {}
        }
    }
    squash(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(c: &[Candidate]) -> Vec<&str> {
        c.iter().map(|c| c.url.as_str()).collect()
    }

    #[test]
    fn link_tags_are_found_and_resolved() {
        let html = r#"<html><head>
            <link rel="stylesheet" href="/s.css">
            <link rel="alternate" hreflang="fr" href="https://example.com/fr">
            <link rel="alternate" type="application/rss+xml" title="Posts &amp; more" href="/feed.xml">
            <LINK REL="Alternate" TYPE="application/atom+xml; charset=utf-8" HREF="atom.xml">
            <link rel="alternate" type="application/feed+json" href="//cdn.example.com/feed.json">
            <link rel="alternate" type="application/rss+xml" href="/feed.xml">
            <link rel="alternate" type="text/html" href="/amp">
            <link rel="feed" href="/other">
            </head><body></body></html>"#;
        let c = links_in_page(html, "https://example.com/blog/post");
        assert_eq!(
            urls(&c),
            [
                "https://example.com/feed.xml",
                "https://example.com/blog/atom.xml",
                "https://cdn.example.com/feed.json",
                "https://example.com/other"
            ]
        );
        assert!(c.iter().all(|c| c.source == Source::LinkTag));
    }

    #[test]
    fn base_href_and_anchor_links() {
        let html = r#"<base href="https://static.example.com/root/"><link rel=alternate type=application/rss+xml href=rss>
            <a href="/about">About</a><a href="https://example.com/rss.xml">RSS</a><a href="https://other.org/rss.xml">Theirs</a>
            <a href="https://example.com/blog/feed/">Feed</a><a href="mailto:a@example.com">Mail</a>
            <a href="https://example.com/index.html">Home</a><a href="https://example.com/index.xml">XML</a>
            <a type="application/atom+xml" href="https://other.org/a">Typed</a>"#;
        let c = links_in_page(html, "https://example.com/");
        assert_eq!(
            c[0],
            Candidate {
                url: "https://static.example.com/root/rss".into(),
                source: Source::LinkTag
            }
        );
        assert_eq!(
            urls(&c[1..]),
            [
                "https://example.com/rss.xml",
                "https://example.com/blog/feed/",
                "https://example.com/index.xml",
                "https://other.org/a"
            ]
        );
        assert!(c[1..].iter().all(|c| c.source == Source::Anchor));
    }

    #[test]
    fn pages_without_feeds_and_bad_input() {
        assert!(links_in_page(
            "<html><body><p>nothing</p></body></html>",
            "https://example.com/"
        )
        .is_empty());
        assert!(links_in_page(
            "<link rel=alternate type=application/rss+xml href='javascript:x'>",
            "https://example.com/"
        )
        .is_empty());
        assert!(links_in_page(
            "<link rel=alternate type=application/rss+xml href='/f'>",
            "not a url"
        )
        .is_empty());
    }

    #[test]
    fn known_sites() {
        let k = |s: &str| -> Vec<String> {
            known_site(&Url::parse(s).unwrap())
                .into_iter()
                .map(|c| c.url)
                .collect()
        };
        assert_eq!(
            k("https://www.youtube.com/channel/UCabc123/videos"),
            ["https://www.youtube.com/feeds/videos.xml?channel_id=UCabc123"]
        );
        assert_eq!(
            k("https://www.youtube.com/playlist?list=PLxyz"),
            ["https://www.youtube.com/feeds/videos.xml?playlist_id=PLxyz"]
        );
        assert_eq!(
            k("https://old.reddit.com/r/rust/"),
            ["https://www.reddit.com/r/rust/.rss"]
        );
        assert_eq!(
            k("https://github.com/rust-lang/rust")[0],
            "https://github.com/rust-lang/rust/releases.atom"
        );
        assert_eq!(
            k("https://github.com/octocat"),
            ["https://github.com/octocat.atom"]
        );
        assert_eq!(
            k("https://gitlab.com/gitlab-org/gitlab-runner/-/tags")[1],
            "https://gitlab.com/gitlab-org/gitlab-runner/-/tags?format=atom"
        );
        assert_eq!(
            k("https://gitlab.com/a/b/c")[0],
            "https://gitlab.com/a/b/c/-/releases.atom"
        );
        assert_eq!(
            k("https://someone.substack.com/p/a-post"),
            ["https://someone.substack.com/feed"]
        );
        assert_eq!(
            k("https://someone.tumblr.com/"),
            ["https://someone.tumblr.com/rss"]
        );
        assert_eq!(
            k("https://x.blogspot.com/2026/01/a.html"),
            ["https://x.blogspot.com/feeds/posts/default"]
        );
        assert_eq!(
            k("https://mastodon.social/@someone"),
            ["https://mastodon.social/@someone.rss"]
        );
        assert_eq!(
            k("https://medium.com/@someone"),
            ["https://medium.com/feed/@someone"]
        );
        assert_eq!(
            k("https://bsky.app/profile/someone.bsky.social"),
            ["https://bsky.app/profile/someone.bsky.social/rss"]
        );
        assert!(k("https://example.com/blog").is_empty());
    }

    #[test]
    fn guesses_cover_the_folder_then_the_root() {
        let g = guesses(&Url::parse("https://example.com/blog/2026/post.html").unwrap());
        assert_eq!(g.len(), MAX_GUESSES);
        assert_eq!(g[0].url, "https://example.com/blog/2026/feed");
        assert_eq!(g[4].url, "https://example.com/feed");
        let g = guesses(&Url::parse("https://example.com/blog").unwrap());
        assert_eq!(g[0].url, "https://example.com/blog/feed");
        let g = guesses(&Url::parse("https://example.com/").unwrap());
        assert_eq!(g.len(), USUAL.len());
        assert_eq!(
            urls(&g[..3]),
            [
                "https://example.com/feed",
                "https://example.com/rss.xml",
                "https://example.com/atom.xml"
            ]
        );
    }

    #[test]
    fn feed_like_urls() {
        let yes = [
            "/rss",
            "/feed",
            "/feed/",
            "/atom.xml",
            "/index.xml",
            "/blog/rss.xml",
            "/x.rss",
            "/x.atom",
            "/feeds/all",
            "/a?format=rss",
            "/feed.json",
            "/p/forge/activity/feed",
        ];
        let no = [
            "/",
            "/about",
            "/index.html",
            "/data.json",
            "/sitemap.xml",
            "/feedback",
            "/rssreader/info.html",
        ];
        for p in yes {
            assert!(
                looks_like_feed_url(&Url::parse(&format!("https://e.com{p}")).unwrap()),
                "{p}"
            );
        }
        for p in no {
            assert!(
                !looks_like_feed_url(&Url::parse(&format!("https://e.com{p}")).unwrap()),
                "{p}"
            );
        }
    }

    #[test]
    fn titles() {
        assert_eq!(
            page_title("<html><head><title> A &amp;\n B </title></head><body><title>no</title>"),
            "A & B"
        );
        assert_eq!(page_title("<body>none</body>"), "");
    }
}
