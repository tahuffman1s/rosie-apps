//! Bookmarks: `bookmarks.tsv` in the app's data folder, `address<TAB>title` per line,
//! the newest first (as the NetSurf app keeps them).

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

pub struct Bookmarks {
    file: PathBuf,
    pub list: Vec<Bookmark>,
}

impl Bookmarks {
    pub fn load(data: &Path) -> Bookmarks {
        let file = data.join("bookmarks.tsv");
        let text = fs::read_to_string(&file).unwrap_or_default();
        let list = text
            .lines()
            .filter_map(|l| {
                let (url, title) = l.split_once('\t').unwrap_or((l, l));
                (!url.is_empty()).then(|| Bookmark {
                    url: url.into(),
                    title: title.into(),
                })
            })
            .collect();
        Bookmarks { file, list }
    }

    pub fn has(&self, url: &str) -> bool {
        self.list.iter().any(|b| b.url == url)
    }

    /// Keep `url`, or let it go if it was kept.
    pub fn toggle(&mut self, url: &str, title: &str) {
        if self.has(url) {
            self.list.retain(|b| b.url != url);
        } else {
            let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ").trim().to_string();
            let title = if title.trim().is_empty() {
                clean(url)
            } else {
                clean(title)
            };
            self.list.insert(
                0,
                Bookmark {
                    url: clean(url),
                    title,
                },
            );
        }
        if let Err(e) = self.save() {
            eprintln!("chromium: {}: {e}", self.file.display());
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let text: String = self
            .list
            .iter()
            .map(|b| format!("{}\t{}\n", b.url, b.title))
            .collect();
        let tmp = self.file.with_extension("tmp");
        fs::write(&tmp, text)?;
        fs::rename(tmp, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_let_go() {
        let d = tempfile::tempdir().unwrap();
        let mut b = Bookmarks::load(d.path());
        b.toggle("https://a.test/", "A\ttitle");
        b.toggle("https://b.test/", "");
        let b = Bookmarks::load(d.path());
        assert_eq!(
            b.list[0],
            Bookmark {
                url: "https://b.test/".into(),
                title: "https://b.test/".into()
            }
        );
        assert_eq!(b.list[1].title, "A title");
        let mut b = b;
        b.toggle("https://a.test/", "");
        assert!(!Bookmarks::load(d.path()).has("https://a.test/"));
    }
}
