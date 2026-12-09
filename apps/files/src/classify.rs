//! File classification and the reader hand-off trait.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileClass {
    Book,
    Image,
    Text,
    Other,
}

/// Extensions Rosie's library reads (mirrors `rosie_library::Format::from_path`), except
/// plain text and HTML which are classed as `Text`.
const BOOK: &[&str] = &[
    "epub", "pdf", "cbz", "fb2", "fbz", "mobi", "prc", "azw", "azw3", "cbr", "rtf", "docx", "odt",
    "djvu", "djv",
];
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "svg"];
const TEXT: &[&str] = &[
    "txt", "md", "log", "conf", "cfg", "ini", "toml", "json", "yaml", "yml", "xml", "csv", "sh",
    "rs", "py", "c", "h", "lua", "html", "htm", "xhtml",
];

fn ext(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

/// True when Rosie's library can read the file (so "Open in Rosie" is offered). Includes
/// `.txt`/`.html`, and `.fb2.zip`, which Rosie reads even though they classify as Text/Other.
pub fn rosie_format_ext(path: &Path) -> bool {
    let Some(e) = ext(path) else { return false };
    match e.as_str() {
        "txt" | "html" | "htm" | "xhtml" => true,
        "zip" => path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase().ends_with(".fb2")),
        e => BOOK.contains(&e),
    }
}

pub fn classify(path: &Path) -> FileClass {
    if rosie_format_ext(path) && ext(path).as_deref() == Some("zip") {
        return FileClass::Book;
    }
    match ext(path) {
        Some(e) if BOOK.contains(&e.as_str()) => FileClass::Book,
        Some(e) if IMAGE.contains(&e.as_str()) => FileClass::Image,
        Some(e) if TEXT.contains(&e.as_str()) => FileClass::Text,
        _ => FileClass::Other,
    }
}

#[derive(Debug)]
pub struct OpenError(pub String);

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for OpenError {}

/// Hand a file to Rosie's reader.
///
/// GAP: the SDK (`rosie-app`) has no open-in-reader call yet. The UI layer implements this
/// trait on top of whatever the SDK provides (likely "exit and ask Rosie to open path"); until
/// then the app can only show the action disabled. Use [`rosie_format_ext`] to decide whether
/// to offer it.
pub trait Opener {
    fn open_in_reader(&mut self, path: &Path) -> Result<(), OpenError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        let c = |s: &str| classify(Path::new(s));
        assert_eq!(c("a/B.EPUB"), FileClass::Book);
        assert_eq!(c("x.azw3"), FileClass::Book);
        assert_eq!(c("x.fb2.zip"), FileClass::Book);
        assert_eq!(c("x.zip"), FileClass::Other);
        assert_eq!(c("p.JPG"), FileClass::Image);
        assert_eq!(c("n.txt"), FileClass::Text);
        assert_eq!(c("noext"), FileClass::Other);
        assert!(rosie_format_ext(Path::new("n.txt")));
        assert!(rosie_format_ext(Path::new("x.fb2.zip")));
        assert!(!rosie_format_ext(Path::new("p.png")));
    }
}
