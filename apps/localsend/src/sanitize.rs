//! File name sanitizing and library routing.

use std::path::{Path, PathBuf};

/// Extensions that go to the books library.
pub const BOOK_EXTENSIONS: &[&str] = &[
    "epub", "pdf", "mobi", "azw", "azw3", "kfx", "fb2", "djvu", "djv", "cbz", "cbr", "txt", "rtf",
    "lit", "prc",
];

/// Reduce a peer-supplied file name to a safe single path component.
/// Directory parts are dropped (both separators), control and reserved characters become `_`,
/// leading dots/spaces and trailing dots/spaces are trimmed, length is capped at 200 bytes
/// (keeping the extension). Never returns an empty string.
pub fn sanitize_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim_matches(|c| c == '.' || c == ' ').to_string();
    if s.len() > 200 {
        let ext = s
            .rfind('.')
            .map(|i| s[i..].to_string())
            .filter(|e| e.len() <= 16)
            .unwrap_or_default();
        let mut cut = 200 - ext.len();
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s = format!("{}{}", &s[..cut], ext);
    }
    if s.is_empty() {
        s = "file".to_string();
    }
    s
}

/// True if the name's extension marks a book.
pub fn is_book(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| BOOK_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// First free path `dir/name`, `dir/name (1).ext`, ... Does not create anything.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|s| s.to_str());
    for i in 1..10_000 {
        let n = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let c = dir.join(n);
        if !c.exists() {
            return c;
        }
    }
    dir.join(format!("{}-{}", crate::random_id(4), name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_dirs_and_bad_chars() {
        assert_eq!(sanitize_file_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_file_name("C:\\x\\y.epub"), "y.epub");
        assert_eq!(sanitize_file_name("a:b*c?.pdf"), "a_b_c_.pdf");
        assert_eq!(sanitize_file_name("..."), "file");
        assert_eq!(sanitize_file_name(""), "file");
        assert_eq!(sanitize_file_name("dir/"), "file");
        assert_eq!(sanitize_file_name(".hidden"), "hidden");
        assert_eq!(sanitize_file_name("a\0b\n.txt"), "a_b_.txt");
        assert_eq!(sanitize_file_name("my image.jpg"), "my image.jpg");
    }

    #[test]
    fn long_names_keep_extension() {
        let n = format!("{}.epub", "x".repeat(500));
        let s = sanitize_file_name(&n);
        assert!(s.len() <= 200 && s.ends_with(".epub"));
        let n = format!("{}.epub", "é".repeat(300));
        let s = sanitize_file_name(&n);
        assert!(s.len() <= 200 && s.ends_with(".epub"));
    }

    #[test]
    fn books() {
        assert!(is_book("A.EPUB"));
        assert!(is_book("x.pdf"));
        assert!(!is_book("x.jpg"));
        assert!(!is_book("epub"));
    }

    #[test]
    fn uniqueness() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), b"x").unwrap();
        assert_eq!(unique_path(d.path(), "a.txt"), d.path().join("a (1).txt"));
        assert_eq!(unique_path(d.path(), "b.txt"), d.path().join("b.txt"));
    }
}
