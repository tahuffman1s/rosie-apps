//! Feed documents to one model: RSS 0.9x/2.0, RSS 1.0 (RDF), Atom 0.3/1.0 and JSON Feed 1.x.

use crate::date;
use crate::markup::{self, escape, Node};
use crate::text::squash;
use crate::url;

/// Most articles taken from one document (the newest come first in practice).
pub const MAX_ENTRIES: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Rss,
    Atom,
    Json,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Rss => "RSS",
            Format::Atom => "Atom",
            Format::Json => "JSON Feed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedFeed {
    pub format: Format,
    /// Plain text; empty when the feed has none.
    pub title: String,
    /// The site the feed belongs to (absolute), or empty.
    pub site_url: String,
    pub description: String,
    pub entries: Vec<ParsedEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedEntry {
    /// The feed's own identifier for the article (guid, id), else its link, else its title.
    pub id: String,
    /// Plain text.
    pub title: String,
    /// Absolute link to the article, or empty.
    pub url: String,
    pub published: Option<i64>,
    pub author: String,
    /// The article body as HTML: the full content when the feed carries it, else the summary.
    pub html: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedError {
    /// Neither XML with a feed root nor JSON Feed.
    NotAFeed,
}

/// Whether `text` looks like a feed at a glance (used before trying to parse a page as one).
pub fn looks_like_feed(text: &str) -> bool {
    let head = &text[..text.len().min(2048)];
    let head = crate::text::clip_bytes(head, 2048)
        .trim_start_matches('\u{feff}')
        .trim_start();
    if head.starts_with('{') {
        return head.contains("jsonfeed.org") || text.contains("\"items\"");
    }
    let lower = head.to_ascii_lowercase();
    ["<rss", "<feed", "<rdf:rdf", "<atom:feed"]
        .iter()
        .any(|t| lower.contains(t))
        && !lower.contains("<html")
}

/// Parse a feed document. `base` is the URL it came from (relative links are resolved against it).
pub fn parse(text: &str, base: &str) -> Result<ParsedFeed, FeedError> {
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('{') {
        return json_feed(trimmed, base);
    }
    let root = markup::parse_xml(trimmed).ok_or(FeedError::NotAFeed)?;
    let local = root.name.rsplit(':').next().unwrap_or("");
    let mut feed = match local {
        "rss" | "rdf" => rss(&root, base),
        "feed" => atom(&root, base),
        _ => return Err(FeedError::NotAFeed),
    };
    feed.entries.truncate(MAX_ENTRIES);
    Ok(feed)
}

fn absolute(base: &str, link: &str) -> String {
    let link = link.trim();
    if link.is_empty() {
        return String::new();
    }
    url::join(base, link).unwrap_or_default()
}

/// Text that may hold markup or entities (RSS titles often do) to plain text.
fn plain(s: &str) -> String {
    if s.contains('<') || s.contains('&') {
        crate::html::to_text(s)
    } else {
        squash(s)
    }
}

/// The id of an entry: its own, else its link, else title and date.
fn entry_id(own: Option<String>, link: &str, title: &str, published: Option<i64>) -> String {
    match own.filter(|s| !s.is_empty()) {
        Some(id) => id,
        None if !link.is_empty() => link.to_string(),
        None => format!("{title}|{}", published.unwrap_or(0)),
    }
}

// ------------------------------------------------------------------ RSS

/// "jane@example.com (Jane Doe)" to "Jane Doe"; a bare address or name stays.
fn rss_author(s: &str) -> String {
    let s = squash(s);
    match (s.find('('), s.rfind(')')) {
        (Some(a), Some(b)) if a < b && s.contains('@') => s[a + 1..b].trim().to_string(),
        _ => s,
    }
}

fn rss(root: &Node, base: &str) -> ParsedFeed {
    let channel = root.child("channel").unwrap_or(root);
    let site_url = channel
        .all("link")
        .map(Node::text)
        .find(|t| !t.is_empty())
        .map(|l| absolute(base, &l))
        .unwrap_or_default();
    // RSS 2.0 nests items in the channel; RSS 1.0 puts them beside it.
    let items = channel.all("item").chain(root.all("item"));
    let entries = items
        .map(|it| {
            let title = it
                .child_text("title")
                .map(|t| plain(&t))
                .unwrap_or_default();
            let guid = it.child("guid");
            let guid_text = guid.map(Node::text).filter(|g| !g.is_empty());
            let mut link = it
                .all("link")
                .map(Node::text)
                .find(|t| !t.is_empty())
                .unwrap_or_default();
            if link.is_empty() {
                // An Atom link inside RSS, or a guid that is a permalink.
                link = it
                    .all("atom:link")
                    .find(|l| l.attr("rel").is_none_or(|r| r == "alternate"))
                    .and_then(|l| l.attr("href"))
                    .unwrap_or("")
                    .to_string();
            }
            if link.is_empty() {
                if let (Some(g), Some(n)) = (&guid_text, guid) {
                    if n.attr("ispermalink") != Some("false") && g.contains("://") {
                        link = g.clone();
                    }
                }
            }
            let url = absolute(base, &link);
            let published = ["pubdate", "dc:date", "published", "updated", "atom:updated"]
                .iter()
                .find_map(|n| it.child_text(n))
                .and_then(|d| date::parse(&d));
            let author = it
                .child_text("dc:creator")
                .or_else(|| it.child_text("author"))
                .map(|a| rss_author(&a))
                .unwrap_or_default();
            let html = it
                .child_text("content:encoded")
                .or_else(|| it.child_text("description"))
                .or_else(|| it.child_text("summary"))
                .or_else(|| {
                    it.child("media:group")
                        .and_then(|g| g.child_text("media:description"))
                        .map(|t| text_as_html(&t))
                })
                .unwrap_or_default();
            let id = entry_id(
                guid_text.or_else(|| it.attr("rdf:about").map(str::to_string)),
                &url,
                &title,
                published,
            );
            ParsedEntry {
                id,
                title,
                url,
                published,
                author,
                html,
            }
        })
        .filter(|e| !(e.title.is_empty() && e.url.is_empty() && e.html.is_empty()))
        .take(MAX_ENTRIES)
        .collect();
    ParsedFeed {
        format: Format::Rss,
        title: channel
            .child_text("title")
            .map(|t| plain(&t))
            .unwrap_or_default(),
        site_url,
        description: channel
            .child_text("description")
            .map(|t| plain(&t))
            .unwrap_or_default(),
        entries,
    }
}

// ------------------------------------------------------------------ Atom

/// Plain text to HTML paragraphs.
fn text_as_html(s: &str) -> String {
    s.split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| format!("<p>{}</p>", escape(p).replace('\n', "<br>")))
        .collect()
}

/// An Atom text construct (`title`, `summary`, `content`) as HTML.
fn atom_html(n: &Node) -> String {
    match n.attr("type").unwrap_or("text") {
        "xhtml" => n.inner_markup(),
        t if t == "html" || t.contains("html") => n.text(),
        _ => text_as_html(&n.text()),
    }
}

/// An Atom text construct as plain text.
fn atom_plain(n: &Node) -> String {
    match n.attr("type").unwrap_or("text") {
        "text" => squash(&n.text()),
        _ => crate::html::to_text(&atom_html(n)),
    }
}

/// The `href` of the link that leads to the page: `rel="alternate"` or no `rel`.
fn atom_link(n: &Node) -> Option<&str> {
    let links: Vec<&Node> = n.all("link").collect();
    links
        .iter()
        .find(|l| {
            l.attr("rel") == Some("alternate") && l.attr("type").is_none_or(|t| t.contains("html"))
        })
        .or_else(|| {
            links
                .iter()
                .find(|l| l.attr("rel").is_none_or(|r| r == "alternate"))
        })
        .and_then(|l| l.attr("href"))
}

fn atom(root: &Node, base: &str) -> ParsedFeed {
    // `<atom:feed>`: drop the prefix everywhere so names match.
    let owned;
    let root = match root.name.split_once(':') {
        Some((prefix, _)) => {
            owned = strip_prefix(root, &format!("{prefix}:"));
            &owned
        }
        None => root,
    };
    let base = root
        .attr("xml:base")
        .and_then(|b| url::join(base, b))
        .unwrap_or_else(|| base.to_string());
    let entries = root
        .all("entry")
        .map(|e| {
            let title = e.child("title").map(atom_plain).unwrap_or_default();
            let url = atom_link(e).map(|l| absolute(&base, l)).unwrap_or_default();
            let published = ["published", "updated", "issued", "modified"]
                .iter()
                .find_map(|n| e.child_text(n))
                .and_then(|d| date::parse(&d));
            let author = e
                .child("author")
                .or_else(|| root.child("author"))
                .and_then(|a| a.child_text("name"))
                .map(|a| squash(&a))
                .unwrap_or_default();
            let html = e
                .child("content")
                .map(atom_html)
                .filter(|h| !h.trim().is_empty())
                .or_else(|| e.child("summary").map(atom_html))
                .or_else(|| {
                    e.child("media:group")
                        .and_then(|g| g.child_text("media:description"))
                        .map(|t| text_as_html(&t))
                })
                .unwrap_or_default();
            let id = entry_id(e.child_text("id"), &url, &title, published);
            ParsedEntry {
                id,
                title,
                url,
                published,
                author,
                html,
            }
        })
        .take(MAX_ENTRIES)
        .collect();
    ParsedFeed {
        format: Format::Atom,
        title: root.child("title").map(atom_plain).unwrap_or_default(),
        site_url: atom_link(root)
            .map(|l| absolute(&base, l))
            .unwrap_or_default(),
        description: root
            .child("subtitle")
            .or_else(|| root.child("tagline"))
            .map(atom_plain)
            .unwrap_or_default(),
        entries,
    }
}

fn strip_prefix(n: &Node, prefix: &str) -> Node {
    Node {
        name: n.name.strip_prefix(prefix).unwrap_or(&n.name).to_string(),
        attrs: n.attrs.clone(),
        children: n
            .children
            .iter()
            .map(|c| match c {
                markup::Child::Node(n) => markup::Child::Node(strip_prefix(n, prefix)),
                markup::Child::Text(t) => markup::Child::Text(t.clone()),
            })
            .collect(),
    }
}

// ------------------------------------------------------------------ JSON Feed

fn json_feed(text: &str, base: &str) -> Result<ParsedFeed, FeedError> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| FeedError::NotAFeed)?;
    let s = |v: &serde_json::Value, k: &str| -> String {
        v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
    };
    let is_feed = s(&v, "version").contains("jsonfeed.org")
        || (v.get("items").is_some_and(|i| i.is_array()) && v.get("title").is_some());
    if !is_feed {
        return Err(FeedError::NotAFeed);
    }
    let author_of = |v: &serde_json::Value| -> String {
        let one = v
            .get("authors")
            .and_then(|a| a.get(0))
            .or_else(|| v.get("author"));
        one.map(|a| s(a, "name")).unwrap_or_default()
    };
    let feed_author = author_of(&v);
    let items = v
        .get("items")
        .and_then(|i| i.as_array())
        .cloned()
        .unwrap_or_default();
    let entries = items
        .iter()
        .take(MAX_ENTRIES)
        .map(|it| {
            let url = absolute(
                base,
                &[s(it, "url"), s(it, "external_url")]
                    .into_iter()
                    .find(|u| !u.is_empty())
                    .unwrap_or_default(),
            );
            let mut html = s(it, "content_html");
            if html.trim().is_empty() {
                html = text_as_html(
                    &[s(it, "content_text"), s(it, "summary")]
                        .into_iter()
                        .find(|u| !u.is_empty())
                        .unwrap_or_default(),
                );
            }
            let mut title = squash(&s(it, "title"));
            if title.is_empty() {
                // Microblog posts have no title: use the start of the text.
                title = crate::text::ellipsize(&crate::html::to_text(&html), 80);
            }
            let published = [s(it, "date_published"), s(it, "date_modified")]
                .iter()
                .find_map(|d| date::parse(d));
            // Ids are strings by the spec; numbers happen.
            let own = match it.get("id") {
                Some(serde_json::Value::String(x)) => Some(x.clone()),
                Some(serde_json::Value::Number(n)) => Some(n.to_string()),
                _ => None,
            };
            let mut author = author_of(it);
            if author.is_empty() {
                author = feed_author.clone();
            }
            ParsedEntry {
                id: entry_id(own, &url, &title, published),
                title,
                url,
                published,
                author,
                html,
            }
        })
        .collect();
    Ok(ParsedFeed {
        format: Format::Json,
        title: squash(&s(&v, "title")),
        site_url: absolute(base, &s(&v, "home_page_url")),
        description: squash(&s(&v, "description")),
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffing() {
        assert!(looks_like_feed(
            "<?xml version=\"1.0\"?>\n<rss version=\"2.0\">"
        ));
        assert!(looks_like_feed(
            "\u{feff}<feed xmlns=\"http://www.w3.org/2005/Atom\">"
        ));
        assert!(looks_like_feed("<rdf:RDF xmlns:rdf=\"x\">"));
        assert!(looks_like_feed(
            "{\"version\":\"https://jsonfeed.org/version/1.1\"}"
        ));
        assert!(!looks_like_feed(
            "<!DOCTYPE html><html><head><link rel=alternate type=application/rss+xml></head>"
        ));
        assert!(!looks_like_feed("{\"error\":\"no\"}"));
        assert!(!looks_like_feed(""));
    }

    #[test]
    fn not_feeds() {
        for s in [
            "",
            "hello",
            "<html><body>x</body></html>",
            "{\"a\":1}",
            "{broken",
            "<opml><body/></opml>",
        ] {
            assert_eq!(
                parse(s, "https://example.com/"),
                Err(FeedError::NotAFeed),
                "{s}"
            );
        }
    }

    #[test]
    fn rss_author_forms() {
        assert_eq!(rss_author("jane@example.com (Jane Doe)"), "Jane Doe");
        assert_eq!(rss_author("Jane Doe"), "Jane Doe");
        assert_eq!(rss_author("jane@example.com"), "jane@example.com");
        assert_eq!(rss_author("Team (EU)"), "Team (EU)");
    }
}
