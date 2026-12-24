//! The feed directory: well-known feeds by topic, shipped with the app (`directory.txt`), so
//! feeds can be found without knowing an address. Looking through it needs no network and
//! tells nobody anything; a feed is fetched, from its own site, only when it is picked.

use std::sync::OnceLock;

const SOURCE: &str = include_str!("../directory.txt");

/// One feed of the directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub url: String,
    pub about: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Topic {
    pub name: String,
    pub feeds: Vec<Entry>,
}

/// Reads the directory format: `[Topic]` lines, then `Name | address | about` lines.
/// Lines that are not of that form are left out.
pub fn parse(text: &str) -> Vec<Topic> {
    let mut out: Vec<Topic> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push(Topic {
                name: name.trim().to_string(),
                feeds: Vec::new(),
            });
            continue;
        }
        // The address may hold a '|' only percent-encoded, so three fields are enough.
        let mut parts = line.splitn(3, " | ").map(str::trim);
        let (Some(name), Some(url)) = (parts.next(), parts.next()) else {
            continue;
        };
        let about = parts.next().unwrap_or("");
        if name.is_empty() || !(url.starts_with("https://") || url.starts_with("http://")) {
            continue;
        }
        if let Some(t) = out.last_mut() {
            t.feeds.push(Entry {
                name: name.to_string(),
                url: url.to_string(),
                about: about.to_string(),
            });
        }
    }
    out.retain(|t| !t.feeds.is_empty());
    out
}

/// The directory shipped with the app.
pub fn topics() -> &'static [Topic] {
    static TOPICS: OnceLock<Vec<Topic>> = OnceLock::new();
    TOPICS.get_or_init(|| parse(SOURCE))
}

/// The feeds matching every word of `query` in their name, description, topic or address,
/// those matching in the name first. Empty for a query without letters or digits.
pub fn search<'a>(topics: &'a [Topic], query: &str) -> Vec<&'a Entry> {
    let q = query.to_lowercase();
    let words: Vec<&str> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(bool, &Entry)> = Vec::new();
    for t in topics {
        for e in &t.feeds {
            let name = e.name.to_lowercase();
            let rest =
                format!("{} {} {}", e.about, t.name, crate::url::host_of(&e.url)).to_lowercase();
            if words.iter().all(|w| name.contains(w) || rest.contains(w))
                && !hits.iter().any(|h| h.1.url == e.url)
            {
                hits.push((!words.iter().all(|w| name.contains(w)), e));
            }
        }
    }
    hits.sort_by_key(|h| h.0); // stable: the directory's order within each group
    hits.into_iter().map(|h| h.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_directory_is_well_formed() {
        let topics = topics();
        assert!(topics.len() >= 10, "{} topics", topics.len());
        let lines = SOURCE
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('['))
            .count();
        let feeds: Vec<&Entry> = topics.iter().flat_map(|t| &t.feeds).collect();
        assert_eq!(
            feeds.len(),
            lines,
            "a line of directory.txt was not understood"
        );
        let mut seen = std::collections::HashSet::new();
        for e in &feeds {
            assert!(crate::url::Url::parse(&e.url).is_some(), "{}", e.url);
            assert!(seen.insert(e.url.as_str()), "listed twice: {}", e.url);
            assert!(!e.about.is_empty(), "{} has no description", e.name);
            assert!(e.name.chars().count() <= 40, "{}", e.name);
        }
    }

    #[test]
    fn parse_skips_what_it_does_not_understand() {
        let t = parse("# c\n[A]\nOne | https://one.example/feed | first\nno address here\nTwo | ftp://two.example | x\n[Empty]\n[B]\nThree | http://three.example/rss\n");
        assert_eq!(t.len(), 2);
        assert_eq!(
            t[0].feeds,
            vec![Entry {
                name: "One".into(),
                url: "https://one.example/feed".into(),
                about: "first".into()
            }]
        );
        assert_eq!(
            (t[1].name.as_str(), t[1].feeds[0].about.as_str()),
            ("B", "")
        );
    }

    #[test]
    fn search_matches_words_anywhere_and_names_first() {
        let t = parse("[Space]\nRocket Notes | https://a.example/f | launches\nDaily Orbit | https://b.example/f | rocket news\n[Food]\nSoup | https://c.example/f | recipes\n");
        let names = |q: &str| {
            search(&t, q)
                .iter()
                .map(|e| e.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("rocket"), ["Rocket Notes", "Daily Orbit"]);
        assert_eq!(names("ROCKET news"), ["Daily Orbit"]);
        assert_eq!(names("space"), ["Rocket Notes", "Daily Orbit"]);
        assert_eq!(names("b.example"), ["Daily Orbit"]);
        assert!(names("knitting").is_empty());
        assert!(names("  ").is_empty());
    }
}
