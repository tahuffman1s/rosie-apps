//! What the app keeps in its data folder: the catalogs (`sources.json`) and the list of
//! downloaded books (`downloads.json`). Passwords are kept as typed: the folder is the app's
//! own, on the device.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::net::Auth;
use crate::text::squash;

/// Most catalogs kept.
pub const MAX_SOURCES: usize = 60;
/// The folder under the books root that downloads go to.
pub const BOOKS_SUBDIR: &str = "OPDS";

/// Write `bytes` to `path` atomically: a `.tmp` sibling, synced, then renamed over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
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

fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, v: &T) {
    if let Err(e) = serde_json::to_vec_pretty(v)
        .map_err(io::Error::other)
        .and_then(|b| write_atomic(path, &b))
    {
        eprintln!("opds: {}: {e}", path.display());
    }
}

/// A catalog the user added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: u32,
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pass: String,
}

impl Source {
    pub fn auth(&self) -> Option<Auth> {
        (!self.user.is_empty() || !self.pass.is_empty()).then(|| Auth {
            user: self.user.clone(),
            pass: self.pass.clone(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sources {
    #[serde(default)]
    next_id: u32,
    #[serde(default)]
    pub list: Vec<Source>,
}

/// Two addresses of the same catalog: scheme, `www.` and a trailing slash do not count.
pub fn same_url(a: &str, b: &str) -> bool {
    let norm = |u: &str| crate::url::display(u).to_ascii_lowercase();
    norm(a) == norm(b)
}

impl Sources {
    pub fn load(dir: &Path) -> Sources {
        let mut s: Sources = read_json(&dir.join("sources.json"));
        s.next_id = s
            .next_id
            .max(s.list.iter().map(|x| x.id + 1).max().unwrap_or(1));
        s
    }

    pub fn save(&self, dir: &Path) {
        write_json(&dir.join("sources.json"), self);
    }

    pub fn get(&self, id: u32) -> Option<&Source> {
        self.list.iter().find(|s| s.id == id)
    }

    pub fn by_url(&self, url: &str) -> Option<&Source> {
        self.list.iter().find(|s| same_url(&s.url, url))
    }

    /// Add a catalog, or update the one with the same address. The id.
    pub fn put(&mut self, title: &str, url: &str, auth: Option<Auth>) -> Option<u32> {
        let a = auth.unwrap_or_default();
        let title = if title.trim().is_empty() {
            crate::url::host_of(url)
        } else {
            squash(title)
        };
        if let Some(s) = self.list.iter_mut().find(|s| same_url(&s.url, url)) {
            (s.title, s.url, s.user, s.pass) = (title, url.to_string(), a.user, a.pass);
            return Some(s.id);
        }
        if self.list.len() >= MAX_SOURCES {
            return None;
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.list.push(Source {
            id,
            title,
            url: url.to_string(),
            user: a.user,
            pass: a.pass,
        });
        Some(id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let n = self.list.len();
        self.list.retain(|s| s.id != id);
        self.list.len() != n
    }
}

/// A book downloaded from a catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub title: String,
    #[serde(default)]
    pub author: String,
    pub path: PathBuf,
    /// The address it came from.
    pub href: String,
    /// The catalog's name.
    #[serde(default)]
    pub from: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Downloads {
    #[serde(default)]
    pub books: Vec<Saved>,
}

impl Downloads {
    /// The list, without the books whose file is gone (deleted in the library).
    pub fn load(dir: &Path) -> Downloads {
        let mut d: Downloads = read_json(&dir.join("downloads.json"));
        d.books.retain(|b| b.path.is_file());
        d
    }

    pub fn save(&self, dir: &Path) {
        write_json(&dir.join("downloads.json"), self);
    }

    /// The file a download address was saved to.
    pub fn find(&self, href: &str) -> Option<&Saved> {
        self.books.iter().find(|b| b.href == href)
    }

    /// Newest first.
    pub fn add(&mut self, book: Saved) {
        self.books
            .retain(|b| b.href != book.href && b.path != book.path);
        self.books.insert(0, book);
    }

    /// Forget the book and delete its file.
    pub fn delete(&mut self, i: usize) -> bool {
        if i >= self.books.len() {
            return false;
        }
        let b = self.books.remove(i);
        let _ = std::fs::remove_file(&b.path);
        true
    }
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
    let cut: String = squash(&cleaned).chars().take(max).collect();
    let cut = cut.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    if cut.is_empty() {
        "untitled".into()
    } else {
        cut
    }
}

/// "Title - Author" as a file name stem.
pub fn book_stem(title: &str, author: &str) -> String {
    let t = safe_name(title, 80);
    if author.trim().is_empty() {
        t
    } else {
        format!("{t} - {}", safe_name(author, 40))
    }
}

/// A path in `dir` for `stem.ext` that is not taken: " (2)", " (3)" are added as needed.
pub fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..10_000)
        .map(|n| dir.join(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// "1.4 MB", "312 KB".
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_are_kept_and_updated() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Sources::load(d.path());
        let a = s
            .put(
                "  Project   Gutenberg ",
                "https://m.gutenberg.org/ebooks.opds/",
                None,
            )
            .unwrap();
        let b = s
            .put(
                "",
                "http://nas.local:8083/opds",
                Some(Auth {
                    user: "me".into(),
                    pass: "pw".into(),
                }),
            )
            .unwrap();
        assert_ne!(a, b);
        assert_eq!(s.get(a).unwrap().title, "Project Gutenberg");
        assert_eq!(
            s.get(b).unwrap().title,
            "nas.local:8083".split(':').next().unwrap()
        );
        // The same address again changes the entry instead of adding one.
        assert_eq!(
            s.put("PG", "https://m.gutenberg.org/ebooks.opds", None),
            Some(a)
        );
        assert_eq!(s.list.len(), 2);
        s.save(d.path());
        let mut back = Sources::load(d.path());
        assert_eq!(back, s);
        assert_eq!(
            back.get(b).unwrap().auth(),
            Some(Auth {
                user: "me".into(),
                pass: "pw".into()
            })
        );
        assert_eq!(back.get(a).unwrap().auth(), None);
        assert!(back.remove(a) && !back.remove(a));
        let c = back.put("New", "https://x.example/opds", None).unwrap();
        assert!(c > b, "ids are not used twice");
    }

    #[test]
    fn downloads_forget_files_that_are_gone() {
        let d = tempfile::tempdir().unwrap();
        let (p1, p2) = (d.path().join("a.epub"), d.path().join("b.epub"));
        std::fs::write(&p1, b"1").unwrap();
        std::fs::write(&p2, b"2").unwrap();
        let mut dl = Downloads::default();
        dl.add(Saved {
            title: "A".into(),
            path: p1.clone(),
            href: "https://x/a".into(),
            ..Saved::default()
        });
        dl.add(Saved {
            title: "B".into(),
            path: p2.clone(),
            href: "https://x/b".into(),
            ..Saved::default()
        });
        assert_eq!(dl.books[0].title, "B");
        dl.save(d.path());
        std::fs::remove_file(&p1).unwrap();
        let mut back = Downloads::load(d.path());
        assert_eq!(back.books.len(), 1);
        assert!(back.find("https://x/b").is_some() && back.find("https://x/a").is_none());
        assert!(back.delete(0));
        assert!(!p2.exists());
    }

    #[test]
    fn names_for_files() {
        assert_eq!(
            book_stem("Moby-Dick; or, The Whale", "Herman Melville"),
            "Moby-Dick; or, The Whale - Herman Melville"
        );
        assert_eq!(book_stem("What? A/B: \"C\"", ""), "What A B C");
        assert_eq!(safe_name("...", 10), "untitled");
        let d = tempfile::tempdir().unwrap();
        assert_eq!(free_path(d.path(), "x", "epub"), d.path().join("x.epub"));
        std::fs::write(d.path().join("x.epub"), b"").unwrap();
        assert_eq!(
            free_path(d.path(), "x", "epub"),
            d.path().join("x (2).epub")
        );
        assert_eq!(size_text(1_500_000), "1.4 MB");
        assert_eq!(size_text(100), "1 KB");
    }
}
