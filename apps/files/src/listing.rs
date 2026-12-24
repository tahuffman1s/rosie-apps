//! Directory listing, sorting, sizes.

use crate::classify::{classify, FileClass};
use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Dir,
    File,
    Symlink,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    /// File size in bytes (0 for directories; see [`dir_size`]).
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub class: FileClass,
    pub hidden: bool,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Dir
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Date,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortSpec {
    pub key: SortKey,
    pub descending: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        SortSpec {
            key: SortKey::Name,
            descending: false,
        }
    }
}

/// List `dir`, directories first, then sorted per `sort`. Unreadable entries are skipped.
/// A symlink to a directory is listed as `Dir` (navigable); other links as `Symlink`.
pub fn list_dir(dir: &Path, sort: SortSpec, show_hidden: bool) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let hidden = name.starts_with('.');
        if hidden && !show_hidden {
            continue;
        }
        let path = e.path();
        let Ok(lm) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let (kind, m) = if lm.file_type().is_symlink() {
            match std::fs::metadata(&path) {
                Ok(m) if m.is_dir() => (EntryKind::Dir, m),
                _ => (EntryKind::Symlink, lm),
            }
        } else if lm.is_dir() {
            (EntryKind::Dir, lm)
        } else {
            (EntryKind::File, lm)
        };
        let class = if kind == EntryKind::Dir {
            FileClass::Other
        } else {
            classify(&path)
        };
        out.push(Entry {
            size: if kind == EntryKind::Dir { 0 } else { m.len() },
            modified: m.modified().ok(),
            name,
            path,
            kind,
            class,
            hidden,
        });
    }
    sort_entries(&mut out, sort);
    Ok(out)
}

pub fn sort_entries(v: &mut [Entry], sort: SortSpec) {
    v.sort_by(|a, b| {
        // Directories always first.
        match (a.is_dir(), b.is_dir()) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }
        let by_name = || natural_cmp(&a.name, &b.name).then_with(|| a.name.cmp(&b.name));
        let key = match sort.key {
            SortKey::Name => by_name(),
            // Directory sizes are not known here; keep them by name.
            SortKey::Size if a.is_dir() => return by_name(),
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Date => a.modified.cmp(&b.modified),
        };
        let key = if sort.descending { key.reverse() } else { key };
        key.then_with(by_name)
    });
}

/// Case-insensitive comparison where digit runs compare numerically ("a2" < "a10").
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut nx = String::new();
                let mut ny = String::new();
                while let Some(c) = a.peek().copied().filter(char::is_ascii_digit) {
                    nx.push(c);
                    a.next();
                }
                while let Some(c) = b.peek().copied().filter(char::is_ascii_digit) {
                    ny.push(c);
                    b.next();
                }
                let (tx, ty) = (nx.trim_start_matches('0'), ny.trim_start_matches('0'));
                let o = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Total bytes of regular files under `path` (symlinks counted by their own size, not followed).
pub fn dir_size(path: &Path) -> u64 {
    tree_stats(path).0
}

/// (bytes, non-directory entry count) of the tree at `path`.
pub fn tree_stats(path: &Path) -> (u64, u64) {
    let Ok(m) = std::fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if !m.is_dir() {
        return (m.len(), 1);
    }
    let (mut bytes, mut files) = (0, 0);
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.flatten() {
            let (b, f) = tree_stats(&e.path());
            bytes += b;
            files += f;
        }
    }
    (bytes, files)
}

/// "0 B", "999 B", "1.0 KB", "12.5 MB" (1024-based, one decimal from KB up).
pub fn human_size(bytes: u64) -> String {
    const U: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64 / 1024.0;
    let mut i = 0;
    while v >= 1023.95 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", U[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn human() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1024), "1.0 KB");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(1024 * 1024), "1.0 MB");
        assert_eq!(human_size(1024 * 1024 * 1024 * 3), "3.0 GB");
        assert_eq!(human_size(1024 * 1024 - 1), "1.0 MB");
    }

    #[test]
    fn natural() {
        assert_eq!(natural_cmp("a2", "a10"), Ordering::Less);
        assert_eq!(natural_cmp("B", "a"), Ordering::Greater);
        assert_eq!(natural_cmp("x", "X"), Ordering::Equal);
    }

    fn fixture() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::create_dir(p.join("zdir")).unwrap();
        fs::create_dir(p.join("adir")).unwrap();
        fs::write(p.join("b.txt"), vec![0; 10]).unwrap();
        fs::write(p.join("a10.epub"), vec![0; 300]).unwrap();
        fs::write(p.join("a2.epub"), vec![0; 20]).unwrap();
        fs::write(p.join(".hid"), b"x").unwrap();
        let t = std::time::SystemTime::UNIX_EPOCH;
        for (n, s) in [("b.txt", 300), ("a10.epub", 100), ("a2.epub", 200)] {
            let f = fs::File::options().write(true).open(p.join(n)).unwrap();
            f.set_modified(t + std::time::Duration::from_secs(s))
                .unwrap();
        }
        d
    }

    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn sorts() {
        let d = fixture();
        let l = |key, descending, hidden| {
            list_dir(d.path(), SortSpec { key, descending }, hidden).unwrap()
        };
        assert_eq!(
            names(&l(SortKey::Name, false, false)),
            ["adir", "zdir", "a2.epub", "a10.epub", "b.txt"]
        );
        assert_eq!(
            names(&l(SortKey::Name, true, false)),
            ["zdir", "adir", "b.txt", "a10.epub", "a2.epub"]
        );
        assert_eq!(
            names(&l(SortKey::Size, false, false)),
            ["adir", "zdir", "b.txt", "a2.epub", "a10.epub"]
        );
        assert_eq!(
            names(&l(SortKey::Date, false, false))[2..],
            ["a10.epub", "a2.epub", "b.txt"]
        );
        assert_eq!(
            names(&l(SortKey::Date, true, false))[2..],
            ["b.txt", "a2.epub", "a10.epub"]
        );
        assert_eq!(l(SortKey::Name, false, true).len(), 6);
        let e = &l(SortKey::Name, false, false);
        assert_eq!(e[2].class, FileClass::Book);
        assert_eq!(e[4].class, FileClass::Text);
        assert_eq!(e[2].size, 20);
    }

    #[test]
    fn sizes() {
        let d = fixture();
        fs::write(d.path().join("adir/f"), vec![0; 100]).unwrap();
        fs::create_dir(d.path().join("adir/sub")).unwrap();
        fs::write(d.path().join("adir/sub/g"), vec![0; 50]).unwrap();
        assert_eq!(dir_size(&d.path().join("adir")), 150);
        assert_eq!(tree_stats(&d.path().join("adir")), (150, 2));
        assert_eq!(dir_size(&d.path().join("nope")), 0);
    }
}
