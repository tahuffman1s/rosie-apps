//! Notes on disk: plain-text/Markdown files in a directory tree.
//!
//! All paths exchanged with the caller are relative to the notes root, use '/' as the
//! separator and are validated (no absolute paths, no `..`).

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug)]
pub enum StoreError {
    Io(io::Error),
    /// Path escapes the root or is otherwise unusable.
    BadPath(String),
    /// Target already exists.
    Exists(String),
    NotFound(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Io(e) => write!(f, "i/o error: {e}"),
            StoreError::BadPath(p) => write!(f, "bad path: {p}"),
            StoreError::Exists(p) => write!(f, "already exists: {p}"),
            StoreError::NotFound(p) => write!(f, "not found: {p}"),
        }
    }
}
impl std::error::Error for StoreError {}
impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::NotFound {
            StoreError::NotFound(e.to_string())
        } else {
            StoreError::Io(e)
        }
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// Most recently modified first.
    Modified,
    /// Case-insensitive title, ascending.
    Title,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteInfo {
    /// Relative path with '/' separators.
    pub path: String,
    pub title: String,
    pub modified: SystemTime,
    pub size: u64,
}

pub struct NoteStore {
    root: PathBuf,
}

const MAX_DEPTH: usize = 8;
const MAX_NAME_CHARS: usize = 80;
const TITLE_PROBE: usize = 4096;

pub fn is_note_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.starts_with('.') && (lower.ends_with(".md") || lower.ends_with(".txt"))
}

/// Turn free text into a safe single path component (without extension).
pub fn safe_filename(title: &str) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for c in title.chars() {
        let c = if c.is_control()
            || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            ' '
        } else {
            c
        };
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
        }
        if out.chars().count() >= MAX_NAME_CHARS {
            break;
        }
    }
    let t = out.trim_matches(|c: char| c == ' ' || c == '.');
    if t.is_empty() {
        "untitled".to_string()
    } else {
        t.to_string()
    }
}

/// Title of a note: first non-blank line with leading `#`s and list/quote markers removed;
/// falls back to the file stem.
pub fn title_of(text: &str, fallback: &str) -> String {
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let t = t.trim_start_matches('#').trim_start_matches('>').trim();
        if !t.is_empty() {
            return t.chars().take(120).collect();
        }
    }
    fallback.to_string()
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name)
}

impl NoteStore {
    pub fn new(root: impl Into<PathBuf>) -> NoteStore {
        NoteStore { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Create the root directory if missing.
    pub fn ensure_root(&self) -> Result<()> {
        fs::create_dir_all(&self.root)?;
        Ok(())
    }

    fn resolve(&self, rel: &str) -> Result<PathBuf> {
        let p = Path::new(rel);
        if rel.is_empty() || p.is_absolute() {
            return Err(StoreError::BadPath(rel.to_string()));
        }
        let mut out = self.root.clone();
        for c in p.components() {
            match c {
                Component::Normal(n) => {
                    // hidden names are reserved for our temp files
                    if n.to_string_lossy().starts_with('.') {
                        return Err(StoreError::BadPath(rel.to_string()));
                    }
                    out.push(n)
                }
                _ => return Err(StoreError::BadPath(rel.to_string())),
            }
        }
        Ok(out)
    }

    fn rel_of(&self, abs: &Path) -> String {
        abs.strip_prefix(&self.root)
            .unwrap_or(abs)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// List every note under the root (recursively), sorted.
    pub fn list(&self, sort: Sort) -> Result<Vec<NoteInfo>> {
        let mut out = Vec::new();
        if self.root.is_dir() {
            self.walk(&self.root, 0, &mut out)?;
        }
        match sort {
            Sort::Modified => out.sort_by(|a, b| {
                b.modified
                    .cmp(&a.modified)
                    .then_with(|| a.path.cmp(&b.path))
            }),
            Sort::Title => out.sort_by(|a, b| {
                a.title
                    .to_lowercase()
                    .cmp(&b.title.to_lowercase())
                    .then_with(|| a.path.cmp(&b.path))
            }),
        }
        Ok(out)
    }

    fn walk(&self, dir: &Path, depth: usize, out: &mut Vec<NoteInfo>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if depth < MAX_DEPTH {
                    self.walk(&entry.path(), depth + 1, out)?;
                }
            } else if meta.is_file() && is_note_file(&name) {
                let title = self.probe_title(&entry.path(), stem(&name));
                out.push(NoteInfo {
                    path: self.rel_of(&entry.path()),
                    title,
                    modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    size: meta.len(),
                });
            }
        }
        Ok(())
    }

    fn probe_title(&self, path: &Path, fallback: &str) -> String {
        use std::io::Read;
        let mut buf = vec![0u8; TITLE_PROBE];
        let n = fs::File::open(path)
            .and_then(|mut f| f.read(&mut buf))
            .unwrap_or(0);
        buf.truncate(n);
        // a cut multi-byte char at the end is dropped by lossy conversion's replacement
        let s = String::from_utf8_lossy(&buf);
        title_of(&s, fallback)
    }

    /// Subfolders (relative paths), recursively, sorted.
    pub fn folders(&self) -> Result<Vec<String>> {
        fn rec(s: &NoteStore, dir: &Path, depth: usize, out: &mut Vec<String>) {
            let Ok(rd) = fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.starts_with('.') && e.path().is_dir() && depth < MAX_DEPTH {
                    out.push(s.rel_of(&e.path()));
                    rec(s, &e.path(), depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        rec(self, &self.root, 0, &mut out);
        out.sort();
        Ok(out)
    }

    pub fn read(&self, rel: &str) -> Result<String> {
        let p = self.resolve(rel)?;
        let bytes = fs::read(&p)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Pick a non-existing file name in `dir` for `base` + `.ext`: "base.ext", "base 2.ext", ...
    fn unique(dir: &Path, base: &str, ext: &str) -> PathBuf {
        let mut n = 1;
        loop {
            let name = if n == 1 {
                format!("{base}.{ext}")
            } else {
                format!("{base} {n}.{ext}")
            };
            let p = dir.join(name);
            if !p.exists() {
                return p;
            }
            n += 1;
        }
    }

    /// Create a new note named after `title` (`ext` is "md" or "txt"; anything else becomes
    /// "md") in optional `folder`, with initial `content`. Returns its relative path.
    pub fn create(
        &self,
        title: &str,
        ext: &str,
        folder: Option<&str>,
        content: &str,
    ) -> Result<String> {
        let ext = if ext.eq_ignore_ascii_case("txt") {
            "txt"
        } else {
            "md"
        };
        let dir = match folder {
            Some(f) if !f.is_empty() => self.resolve(f)?,
            _ => self.root.clone(),
        };
        fs::create_dir_all(&dir)?;
        let path = Self::unique(&dir, &safe_filename(title), ext);
        // create_new so a race cannot clobber an existing note
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        Ok(self.rel_of(&path))
    }

    /// Atomically replace the note's contents (write temp file, fsync, rename).
    pub fn save(&self, rel: &str, content: &str) -> Result<()> {
        let path = self.resolve(rel)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tmp = path.with_file_name(format!(".{name}.tmp"));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let res = (|| -> io::Result<()> {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(content.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, &path)?;
            if let Some(parent) = path.parent() {
                if let Ok(d) = fs::File::open(parent) {
                    let _ = d.sync_all();
                }
            }
            Ok(())
        })();
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        Ok(res?)
    }

    /// Rename a note to `new_title` (made filename-safe), keeping its folder and
    /// extension. Returns the new relative path. Collisions get " 2", " 3"... suffixes.
    pub fn rename(&self, rel: &str, new_title: &str) -> Result<String> {
        let from = self.resolve(rel)?;
        if !from.is_file() {
            return Err(StoreError::NotFound(rel.to_string()));
        }
        let name = from.file_name().unwrap().to_string_lossy().into_owned();
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_string())
            .unwrap_or_else(|| "md".into());
        let dir = from.parent().unwrap().to_path_buf();
        let base = safe_filename(new_title);
        let same = dir.join(format!("{base}.{ext}"));
        if same == from {
            return Ok(self.rel_of(&from));
        }
        let to = Self::unique(&dir, &base, &ext);
        fs::rename(&from, &to)?;
        Ok(self.rel_of(&to))
    }

    pub fn delete(&self, rel: &str) -> Result<()> {
        let p = self.resolve(rel)?;
        if !p.is_file() {
            return Err(StoreError::NotFound(rel.to_string()));
        }
        fs::remove_file(p)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn store() -> (tempfile::TempDir, NoteStore) {
        let d = tempfile::tempdir().unwrap();
        let s = NoteStore::new(d.path().join("notes"));
        (d, s)
    }

    #[test]
    fn filename_safety() {
        assert_eq!(safe_filename("a/b\\c:d*e?"), "a b c d e");
        assert_eq!(safe_filename("  ..hidden.. "), "hidden");
        assert_eq!(safe_filename(".."), "untitled");
        assert_eq!(safe_filename(""), "untitled");
        assert_eq!(safe_filename("tab\tnew\nline"), "tab new line");
        assert_eq!(
            safe_filename(&"é".repeat(200)).chars().count(),
            MAX_NAME_CHARS
        );
        assert_eq!(safe_filename("Ünï cödé"), "Ünï cödé");
    }

    #[test]
    fn titles() {
        assert_eq!(title_of("\n\n## Hello there\nbody", "f"), "Hello there");
        assert_eq!(title_of("plain first\nsecond", "f"), "plain first");
        assert_eq!(title_of("  \n# \n", "fallback"), "fallback");
        assert_eq!(title_of("", "fb"), "fb");
    }

    #[test]
    fn create_unique_and_list() {
        let (_d, s) = store();
        let a = s.create("My Note", "md", None, "# My Note\nbody").unwrap();
        let b = s.create("My Note", "md", None, "second").unwrap();
        let c = s.create("x/../y", "txt", Some("sub/deep"), "hi").unwrap();
        assert_eq!(a, "My Note.md");
        assert_eq!(b, "My Note 2.md");
        assert_eq!(c, "sub/deep/x .. y.txt");
        let l = s.list(Sort::Title).unwrap();
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].title, "hi");
        assert_eq!(s.folders().unwrap(), vec!["sub", "sub/deep"]);
        assert_eq!(s.read(&a).unwrap(), "# My Note\nbody");
    }

    #[test]
    fn ignores_other_files_and_hidden() {
        let (_d, s) = store();
        s.ensure_root().unwrap();
        fs::write(s.root().join("a.png"), b"x").unwrap();
        fs::write(s.root().join(".hid.md"), b"x").unwrap();
        fs::write(s.root().join("UP.MD"), b"# Up").unwrap();
        fs::write(s.root().join("t.txt"), b"").unwrap();
        let l = s.list(Sort::Title).unwrap();
        assert_eq!(
            l.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(),
            vec!["t", "Up"]
        );
        assert!(NoteStore::new("/nonexistent/zzz")
            .list(Sort::Title)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn sort_modified_newest_first() {
        let (_d, s) = store();
        let a = s.create("a", "md", None, "A").unwrap();
        let b = s.create("b", "md", None, "B").unwrap();
        let t = SystemTime::now();
        let set = |rel: &str, when: SystemTime| {
            let f = fs::File::options()
                .write(true)
                .open(s.root().join(rel))
                .unwrap();
            f.set_modified(when).unwrap();
        };
        set(&a, t);
        set(&b, t - Duration::from_secs(100));
        let l = s.list(Sort::Modified).unwrap();
        assert_eq!(l[0].path, "a.md");
        assert_eq!(l[1].path, "b.md");
        assert_eq!(s.list(Sort::Title).unwrap()[0].path, "a.md");
    }

    #[test]
    fn atomic_save() {
        let (_d, s) = store();
        let p = s.create("n", "md", None, "old").unwrap();
        s.save(&p, "new content").unwrap();
        assert_eq!(s.read(&p).unwrap(), "new content");
        let names: Vec<_> = fs::read_dir(s.root())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "temp file must not linger: {names:?}");
    }

    #[test]
    fn rename_and_delete() {
        let (_d, s) = store();
        let a = s.create("a", "md", Some("f"), "x").unwrap();
        s.create("b", "md", Some("f"), "y").unwrap();
        assert_eq!(s.rename(&a, "b").unwrap(), "f/b 2.md");
        assert_eq!(s.rename("f/b 2.md", "b 2").unwrap(), "f/b 2.md");
        assert_eq!(s.rename("f/b 2.md", "new/name").unwrap(), "f/new name.md");
        assert!(matches!(
            s.rename("f/zz.md", "q"),
            Err(StoreError::NotFound(_))
        ));
        s.delete("f/new name.md").unwrap();
        assert!(matches!(
            s.delete("f/new name.md"),
            Err(StoreError::NotFound(_))
        ));
        assert_eq!(s.list(Sort::Title).unwrap().len(), 1);
    }

    #[test]
    fn path_traversal_rejected() {
        let (_d, s) = store();
        for bad in [
            "../x.md",
            "/etc/passwd",
            "a/../../x.md",
            "",
            ".hidden.md",
            "a/.x.md",
        ] {
            assert!(matches!(s.read(bad), Err(StoreError::BadPath(_))), "{bad}");
            assert!(
                matches!(s.save(bad, "x"), Err(StoreError::BadPath(_))),
                "{bad}"
            );
        }
        assert!(s.create("t", "md", Some("../out"), "").is_err());
    }

    #[test]
    fn invalid_utf8_read_lossy() {
        let (_d, s) = store();
        s.ensure_root().unwrap();
        fs::write(s.root().join("b.txt"), [0x68, 0xff, 0x69]).unwrap();
        assert_eq!(s.read("b.txt").unwrap(), "h\u{fffd}i");
    }
}
