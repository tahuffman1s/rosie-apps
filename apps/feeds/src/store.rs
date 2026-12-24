//! What the app keeps in its data folder:
//!
//! - `settings.json`: [`Settings`].
//! - `feeds.json`: the subscriptions ([`Subs`]), with unread counts, so the first screen
//!   needs no other file.
//! - `feeds/<id>.json`: the articles of one feed ([`FeedFile`]): titles, links, dates, read
//!   marks.
//! - `feeds/<id>.content.json`: their bodies as HTML ([`Contents`]), read only when an
//!   article is opened.
//!
//! Files are written atomically; a missing, corrupt, oversized or wrong-version file reads
//! as empty.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::feed::{ParsedEntry, ParsedFeed};
use crate::text::{clip_bytes, fnv64};

/// Most feeds that can be subscribed to.
pub const MAX_FEEDS: usize = 150;
/// Largest article body kept (bytes of HTML).
pub const MAX_BODY: usize = 256 << 10;
/// Largest data file read back.
const MAX_FILE: u64 = 48 << 20;
/// Format version of the files.
pub const VERSION: u32 = 1;

/// Write `bytes` to `path` atomically: a `.tmp` sibling, synced, then renamed over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_json<T: Serialize>(path: &Path, v: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_atomic(path, &serde_json::to_vec(v).map_err(io::Error::other)?)
}

// ------------------------------------------------------------------ settings

/// How many articles of a feed are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keep {
    N50,
    #[default]
    N100,
    N200,
}

impl Keep {
    pub fn count(self) -> usize {
        match self {
            Keep::N50 => 50,
            Keep::N100 => 100,
            Keep::N200 => 200,
        }
    }
    pub fn next(self) -> Keep {
        match self {
            Keep::N50 => Keep::N100,
            Keep::N100 => Keep::N200,
            Keep::N200 => Keep::N50,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
    Huge,
}

impl TextSize {
    pub fn label(self) -> &'static str {
        match self {
            TextSize::Small => "Small",
            TextSize::Medium => "Medium",
            TextSize::Large => "Large",
            TextSize::Huge => "Extra large",
        }
    }
    pub fn next(self) -> TextSize {
        match self {
            TextSize::Small => TextSize::Medium,
            TextSize::Medium => TextSize::Large,
            TextSize::Large => TextSize::Huge,
            TextSize::Huge => TextSize::Small,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Fetch the feeds when the app opens (when they are older than half an hour).
    pub refresh_on_open: bool,
    pub keep: Keep,
    pub text_size: TextSize,
    /// Article text in the serif face (Literata); off: the sans face (Inter).
    pub serif: bool,
    /// The article list shows only unread articles.
    pub unread_only: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            refresh_on_open: true,
            keep: Keep::default(),
            text_size: TextSize::default(),
            serif: true,
            unread_only: true,
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Settings {
        read_json(&dir.join("settings.json")).unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        write_json(&dir.join("settings.json"), self)
    }
}

// ------------------------------------------------------------------ subscriptions

/// One subscription.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sub {
    pub id: u32,
    pub title: String,
    /// The feed's address.
    pub url: String,
    /// The site it belongs to, or empty.
    pub site_url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// When the feed was last fetched successfully (unix), 0: never.
    pub last_ok: i64,
    /// When it was last tried.
    pub last_try: i64,
    /// Why the last try failed.
    pub error: Option<String>,
    pub unread: usize,
    pub total: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Subs {
    pub version: u32,
    pub next_id: u32,
    pub feeds: Vec<Sub>,
}

impl Default for Subs {
    fn default() -> Self {
        Subs {
            version: VERSION,
            next_id: 1,
            feeds: Vec::new(),
        }
    }
}

/// The same feed address apart from scheme, `www.` and a trailing slash.
pub fn same_url(a: &str, b: &str) -> bool {
    let norm = |u: &str| crate::url::display(u).to_ascii_lowercase();
    norm(a) == norm(b)
}

impl Subs {
    pub fn load(dir: &Path) -> Subs {
        let mut s: Subs = read_json(&dir.join("feeds.json"))
            .filter(|s: &Subs| s.version == VERSION)
            .unwrap_or_default();
        s.feeds.truncate(MAX_FEEDS);
        s.next_id = s
            .next_id
            .max(s.feeds.iter().map(|f| f.id + 1).max().unwrap_or(1));
        s
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        write_json(&dir.join("feeds.json"), self)
    }

    pub fn get(&self, id: u32) -> Option<&Sub> {
        self.feeds.iter().find(|f| f.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Sub> {
        self.feeds.iter_mut().find(|f| f.id == id)
    }

    /// The subscription with this feed address, if any.
    pub fn by_url(&self, url: &str) -> Option<&Sub> {
        self.feeds.iter().find(|f| same_url(&f.url, url))
    }

    /// Subscribe. Returns the id: the existing one when the address is subscribed already,
    /// None when the list is full.
    pub fn add(&mut self, title: &str, url: &str, site_url: &str) -> Option<u32> {
        if let Some(f) = self.by_url(url) {
            return Some(f.id);
        }
        if self.feeds.len() >= MAX_FEEDS {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        let title = if title.trim().is_empty() {
            crate::url::host_of(url)
        } else {
            title.trim().to_string()
        };
        self.feeds.push(Sub {
            id,
            title,
            url: url.to_string(),
            site_url: site_url.to_string(),
            ..Sub::default()
        });
        Some(id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let n = self.feeds.len();
        self.feeds.retain(|f| f.id != id);
        self.feeds.len() != n
    }

    /// Unread articles over all feeds.
    pub fn unread(&self) -> usize {
        self.feeds.iter().map(|f| f.unread).sum()
    }
}

// ------------------------------------------------------------------ articles

/// One article of a feed (without its body).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Stable key: hash of the feed's id for the article, in hex.
    pub key: String,
    pub title: String,
    pub url: String,
    pub author: String,
    /// When it was published; when the feed gives no date, when it was first seen.
    pub published: i64,
    pub read: bool,
    /// The body is the page's full text, fetched from `url`.
    pub full: bool,
}

/// The articles of one feed, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedFile {
    pub version: u32,
    pub entries: Vec<Entry>,
    /// Keys (hashes) of articles the feed still lists but that are no longer kept, so they
    /// do not come back as new.
    pub known: Vec<u64>,
}

impl Default for FeedFile {
    fn default() -> Self {
        FeedFile {
            version: VERSION,
            entries: Vec::new(),
            known: Vec::new(),
        }
    }
}

/// Article bodies (HTML) by article key.
pub type Contents = BTreeMap<String, String>;

/// The key of an article id.
pub fn key_of(id: &str) -> String {
    format!("{:016x}", fnv64(id))
}

fn feed_path(dir: &Path, id: u32) -> PathBuf {
    dir.join("feeds").join(format!("{id}.json"))
}

fn content_path(dir: &Path, id: u32) -> PathBuf {
    dir.join("feeds").join(format!("{id}.content.json"))
}

pub fn load_feed(dir: &Path, id: u32) -> FeedFile {
    read_json(&feed_path(dir, id))
        .filter(|f: &FeedFile| f.version == VERSION)
        .unwrap_or_default()
}

pub fn save_feed(dir: &Path, id: u32, f: &FeedFile) -> io::Result<()> {
    write_json(&feed_path(dir, id), f)
}

pub fn load_contents(dir: &Path, id: u32) -> Contents {
    read_json(&content_path(dir, id)).unwrap_or_default()
}

pub fn save_contents(dir: &Path, id: u32, c: &Contents) -> io::Result<()> {
    write_json(&content_path(dir, id), c)
}

/// Delete a feed's files (missing is fine).
pub fn remove_feed(dir: &Path, id: u32) {
    let _ = std::fs::remove_file(feed_path(dir, id));
    let _ = std::fs::remove_file(content_path(dir, id));
}

/// Delete article files (and leftover `.tmp` files) of feeds that are not subscribed.
pub fn prune(dir: &Path, subs: &Subs) {
    let Ok(rd) = std::fs::read_dir(dir.join("feeds")) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let id: Option<u32> = name.split('.').next().and_then(|s| s.parse().ok());
        let ours = name.ends_with(".json") || name.ends_with(".tmp");
        if ours && !id.is_some_and(|id| subs.get(id).is_some()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// What a merge changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// Articles that were not known before.
    pub new: usize,
    /// Anything changed, so the files need writing.
    pub changed: bool,
}

fn clip_body(html: &str) -> String {
    clip_bytes(html, MAX_BODY).to_string()
}

/// Merge a fetched feed into the stored articles.
///
/// - An article not seen before is added unread. Its date is the feed's; without one, or
///   with one in the future, `now`.
/// - A known article keeps its read mark; its title, link and body follow the feed, except
///   that a body replaced by the page's full text stays.
/// - The newest `keep` articles are kept. Older ones that the feed still lists are
///   remembered by key only (`known`); older ones it no longer lists are forgotten.
pub fn merge(
    file: &mut FeedFile,
    contents: &mut Contents,
    parsed: &ParsedFeed,
    now: i64,
    keep: usize,
) -> Merged {
    let mut out = Merged::default();
    let mut listed: Vec<u64> = Vec::with_capacity(parsed.entries.len());
    for (i, p) in parsed.entries.iter().enumerate() {
        let hash = fnv64(&p.id);
        if listed.contains(&hash) {
            continue; // the same id twice in one document
        }
        listed.push(hash);
        let key = format!("{hash:016x}");
        let title = entry_title(p);
        if let Some(e) = file.entries.iter_mut().find(|e| e.key == key) {
            if e.title != title || e.url != p.url {
                e.title = title;
                e.url = p.url.clone();
                out.changed = true;
            }
            if !e.full && !p.html.is_empty() {
                let body = clip_body(&p.html);
                if contents.get(&key) != Some(&body) {
                    contents.insert(key, body);
                    out.changed = true;
                }
            }
            continue;
        }
        if file.known.contains(&hash) {
            continue;
        }
        // Without a date, keep the feed's order: earlier in the document is newer.
        let published = match p.published {
            Some(t) if t <= now + 3600 => t.min(now),
            _ => now - i as i64,
        };
        file.entries.push(Entry {
            key: key.clone(),
            title,
            url: p.url.clone(),
            author: p.author.clone(),
            published,
            read: false,
            full: false,
        });
        if !p.html.is_empty() {
            contents.insert(key, clip_body(&p.html));
        }
        out.new += 1;
        out.changed = true;
    }
    file.entries.sort_by_key(|e| std::cmp::Reverse(e.published));
    if file.entries.len() > keep {
        for e in file.entries.split_off(keep) {
            contents.remove(&e.key);
            if let Ok(h) = u64::from_str_radix(&e.key, 16) {
                if listed.contains(&h) {
                    file.known.push(h);
                }
            }
            // Dropped before it was ever counted: not news.
            out.changed = true;
        }
    }
    // Forget keys the feed no longer lists.
    let before = file.known.len();
    file.known.retain(|h| listed.contains(h));
    file.known.sort_unstable();
    file.known.dedup();
    out.changed |= file.known.len() != before;
    // Bodies without an article (a crash between two writes).
    let n = contents.len();
    contents.retain(|k, _| file.entries.iter().any(|e| &e.key == k));
    out.changed |= contents.len() != n;
    // New articles that were trimmed right away do not count.
    out.new = out.new.min(file.entries.iter().filter(|e| !e.read).count());
    out
}

fn entry_title(p: &ParsedEntry) -> String {
    if !p.title.is_empty() {
        return crate::text::ellipsize(&p.title, 300);
    }
    let text = crate::html::to_text(clip_bytes(&p.html, 2000));
    if text.is_empty() {
        "(no title)".into()
    } else {
        crate::text::ellipsize(&text, 80)
    }
}

/// Unread and total counts of a feed file.
pub fn counts(file: &FeedFile) -> (usize, usize) {
    (
        file.entries.iter().filter(|e| !e.read).count(),
        file.entries.len(),
    )
}

/// A file name that FAT32 takes: no `\ / : * ? " < > |` or control characters, no leading
/// or trailing dots and spaces, at most `max` characters; "untitled" when nothing is left.
pub fn safe_name(s: &str, max: usize) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let cleaned = crate::text::squash(&cleaned);
    let cut: String = cleaned.chars().take(max).collect();
    let cut = cut.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    if cut.is_empty() {
        "untitled".into()
    } else {
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Format;

    fn entry(id: &str, t: Option<i64>, html: &str) -> ParsedEntry {
        ParsedEntry {
            id: id.into(),
            title: format!("T {id}"),
            url: format!("https://e.com/{id}"),
            published: t,
            author: String::new(),
            html: html.into(),
        }
    }

    fn feed(entries: Vec<ParsedEntry>) -> ParsedFeed {
        ParsedFeed {
            format: Format::Rss,
            title: "F".into(),
            site_url: String::new(),
            description: String::new(),
            entries,
        }
    }

    const NOW: i64 = 1_797_000_000;

    #[test]
    fn new_articles_are_unread_and_sorted_newest_first() {
        let (mut f, mut c) = (FeedFile::default(), Contents::new());
        let m = merge(
            &mut f,
            &mut c,
            &feed(vec![
                entry("a", Some(NOW - 300), "<p>A</p>"),
                entry("b", Some(NOW - 100), ""),
                entry("c", None, "C"),
            ]),
            NOW,
            10,
        );
        assert_eq!(
            m,
            Merged {
                new: 3,
                changed: true
            }
        );
        // "c" has no date: it counts as seen now, so it sorts first.
        assert_eq!(
            f.entries
                .iter()
                .map(|e| e.title.as_str())
                .collect::<Vec<_>>(),
            ["T c", "T b", "T a"]
        );
        assert!(f.entries.iter().all(|e| !e.read));
        assert_eq!(c.len(), 2);
        assert_eq!(counts(&f), (3, 3));
    }

    #[test]
    fn a_second_fetch_keeps_read_marks_and_adds_only_new() {
        let (mut f, mut c) = (FeedFile::default(), Contents::new());
        merge(
            &mut f,
            &mut c,
            &feed(vec![entry("a", Some(NOW - 300), "one")]),
            NOW,
            10,
        );
        f.entries[0].read = true;
        let m = merge(
            &mut f,
            &mut c,
            &feed(vec![
                entry("b", Some(NOW - 10), "two"),
                entry("a", Some(NOW - 300), "one, edited"),
            ]),
            NOW,
            10,
        );
        assert_eq!(
            m,
            Merged {
                new: 1,
                changed: true
            }
        );
        assert_eq!(f.entries.len(), 2);
        assert!(f.entries.iter().find(|e| e.title == "T a").unwrap().read);
        assert_eq!(c[&key_of("a")], "one, edited");
        // Nothing new, nothing changed.
        let m = merge(
            &mut f,
            &mut c,
            &feed(vec![
                entry("b", Some(NOW - 10), "two"),
                entry("a", Some(NOW - 300), "one, edited"),
            ]),
            NOW,
            10,
        );
        assert_eq!(m, Merged::default());
    }

    #[test]
    fn trimmed_articles_still_listed_do_not_come_back() {
        let (mut f, mut c) = (FeedFile::default(), Contents::new());
        let all: Vec<ParsedEntry> = (0..8)
            .map(|i| entry(&format!("e{i}"), Some(NOW - 100 * i), "x"))
            .collect();
        let m = merge(&mut f, &mut c, &feed(all.clone()), NOW, 3);
        assert_eq!(m.new, 3);
        assert_eq!(f.entries.len(), 3);
        assert_eq!(f.known.len(), 5);
        assert_eq!(c.len(), 3);
        let m = merge(&mut f, &mut c, &feed(all.clone()), NOW, 3);
        assert_eq!(m, Merged::default());
        // The feed drops its oldest five: their keys are forgotten.
        let m = merge(&mut f, &mut c, &feed(all[..3].to_vec()), NOW, 3);
        assert!(m.changed && m.new == 0);
        assert!(f.known.is_empty());
    }

    #[test]
    fn a_full_text_body_is_not_overwritten_by_the_summary() {
        let (mut f, mut c) = (FeedFile::default(), Contents::new());
        merge(
            &mut f,
            &mut c,
            &feed(vec![entry("a", Some(NOW), "summary")]),
            NOW,
            10,
        );
        f.entries[0].full = true;
        c.insert(key_of("a"), "<p>the whole article</p>".into());
        merge(
            &mut f,
            &mut c,
            &feed(vec![entry("a", Some(NOW), "summary v2")]),
            NOW,
            10,
        );
        assert_eq!(c[&key_of("a")], "<p>the whole article</p>");
    }

    #[test]
    fn odd_dates_duplicates_and_missing_titles() {
        let (mut f, mut c) = (FeedFile::default(), Contents::new());
        let mut untitled = entry(
            "u",
            None,
            "<p>Just some text of a post without a title.</p>",
        );
        untitled.title.clear();
        let mut bare = entry("v", None, "");
        bare.title.clear();
        let m = merge(
            &mut f,
            &mut c,
            &feed(vec![
                entry("future", Some(NOW + 10 * 86_400), ""),
                entry("future", Some(NOW), "dup"),
                untitled,
                bare,
            ]),
            NOW,
            10,
        );
        assert_eq!(m.new, 3);
        assert!(f.entries.iter().all(|e| e.published <= NOW));
        assert!(f
            .entries
            .iter()
            .any(|e| e.title == "Just some text of a post without a title."));
        assert!(f.entries.iter().any(|e| e.title == "(no title)"));
    }

    #[test]
    fn huge_bodies_are_clipped() {
        let (mut f, mut c) = (FeedFile::default(), Contents::new());
        merge(
            &mut f,
            &mut c,
            &feed(vec![entry("a", Some(NOW), &"é".repeat(MAX_BODY))]),
            NOW,
            10,
        );
        assert!(c[&key_of("a")].len() <= MAX_BODY);
    }

    #[test]
    fn subscriptions() {
        let mut s = Subs::default();
        let a = s
            .add("A", "https://example.com/feed", "https://example.com/")
            .unwrap();
        assert_eq!(
            s.add("A again", "http://www.example.com/feed/", ""),
            Some(a)
        );
        let b = s.add("", "https://other.org/rss.xml", "").unwrap();
        assert_ne!(a, b);
        assert_eq!(s.get(b).unwrap().title, "other.org");
        assert!(s.remove(a) && !s.remove(a));
        let c = s.add("C", "https://example.com/feed", "").unwrap();
        assert!(c > b, "ids are not reused");
        s.feeds = (0..MAX_FEEDS as u32)
            .map(|i| Sub {
                id: i + 10,
                url: format!("https://e.com/{i}"),
                ..Sub::default()
            })
            .collect();
        assert_eq!(s.add("X", "https://full.example/feed", ""), None);
    }

    #[test]
    fn files_round_trip_and_bad_files_read_as_empty() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Subs::default();
        let id = s.add("A", "https://example.com/feed", "").unwrap();
        s.save(d.path()).unwrap();
        assert_eq!(Subs::load(d.path()), s);
        let (mut f, mut c) = (FeedFile::default(), Contents::new());
        merge(
            &mut f,
            &mut c,
            &feed(vec![entry("a", Some(NOW), "body")]),
            NOW,
            10,
        );
        save_feed(d.path(), id, &f).unwrap();
        save_contents(d.path(), id, &c).unwrap();
        assert_eq!(load_feed(d.path(), id), f);
        assert_eq!(load_contents(d.path(), id), c);
        // Corrupt, wrong version, missing.
        std::fs::write(d.path().join("feeds.json"), b"{not json").unwrap();
        assert_eq!(Subs::load(d.path()), Subs::default());
        std::fs::write(
            d.path().join("feeds/7.json"),
            b"{\"version\":99,\"entries\":[{\"key\":\"x\"}]}",
        )
        .unwrap();
        assert_eq!(load_feed(d.path(), 7), FeedFile::default());
        assert_eq!(load_feed(d.path(), 12345), FeedFile::default());
        assert!(load_contents(d.path(), 12345).is_empty());
        // Prune removes files of unknown feeds and leftovers; keeps the subscribed one.
        std::fs::write(d.path().join("feeds/9.json.tmp"), b"x").unwrap();
        prune(d.path(), &s);
        let left: Vec<String> = std::fs::read_dir(d.path().join("feeds"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left.len(), 2, "{left:?}");
        remove_feed(d.path(), id);
        assert_eq!(
            std::fs::read_dir(d.path().join("feeds")).unwrap().count(),
            0
        );
        let st = Settings {
            serif: false,
            keep: Keep::N200,
            ..Settings::default()
        };
        st.save(d.path()).unwrap();
        assert_eq!(Settings::load(d.path()), st);
    }

    #[test]
    fn safe_names() {
        assert_eq!(
            safe_name("What is 2/3 of a \"thing\"? <Part 1>", 40),
            "What is 2 3 of a thing Part 1"
        );
        assert_eq!(safe_name("  ..hidden..  ", 40), "hidden");
        assert_eq!(safe_name("???", 40), "untitled");
        assert_eq!(safe_name("abcdefgh", 4), "abcd");
        assert_eq!(safe_name("a\u{0}b\nc", 40), "a b c");
    }
}
