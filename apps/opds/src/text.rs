//! Bytes to text (character sets), and small string helpers.

/// The Unicode character of a Windows-1252 byte in 0x80..=0x9F (undefined ones map to U+FFFD).
pub fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{fffd}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{fffd}', 'Ž',
        '\u{fffd}', '\u{fffd}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ',
        '\u{fffd}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[(b - 0x80) as usize],
        b => b as char,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Charset {
    Utf8,
    Latin1,
    Utf16Le,
    Utf16Be,
}

fn charset_by_name(name: &str) -> Option<Charset> {
    let n = name.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    match n.as_str() {
        "utf-8" | "utf8" | "us-ascii" | "ascii" => Some(Charset::Utf8),
        "iso-8859-1" | "iso8859-1" | "latin1" | "latin-1" | "windows-1252" | "cp1252"
        | "iso-8859-15" => Some(Charset::Latin1),
        "utf-16" | "utf-16le" => Some(Charset::Utf16Le),
        "utf-16be" => Some(Charset::Utf16Be),
        _ => None,
    }
}

/// The value after `key` (ASCII case-insensitive) in `s`: `charset=utf-8`, `encoding="x"`.
fn value_after<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let at = s.to_ascii_lowercase().find(key)? + key.len();
    let v = s[at..].trim_start().strip_prefix('=')?.trim_start();
    let v = v.trim_start_matches(['"', '\'']);
    let end = v
        .find(|c: char| {
            c == '"' || c == '\'' || c == ';' || c == '>' || c == '?' || c.is_whitespace()
        })
        .unwrap_or(v.len());
    Some(&v[..end])
}

fn utf16(body: &[u8], le: bool) -> String {
    let units: Vec<u16> = body
        .chunks_exact(2)
        .map(|c| {
            if le {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// Decode a response body. The character set comes from a byte-order mark, else the
/// `Content-Type` header, else the document's own declaration (`<?xml encoding=`, `<meta
/// charset=`), else UTF-8. UTF-8, UTF-16 and Windows-1252 (covering ISO-8859-1) are known;
/// other sets are read as UTF-8 with bad bytes replaced. Valid UTF-8 always wins over a
/// declared 8-bit set, because servers mislabel it far more often than the reverse.
pub fn decode(body: &[u8], content_type: &str) -> String {
    if let Some(b) = body.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(b).into_owned();
    }
    if let Some(b) = body.strip_prefix(&[0xff, 0xfe]) {
        return utf16(b, true);
    }
    if let Some(b) = body.strip_prefix(&[0xfe, 0xff]) {
        return utf16(b, false);
    }
    let head = String::from_utf8_lossy(&body[..body.len().min(1024)]).into_owned();
    let declared = value_after(content_type, "charset")
        .and_then(charset_by_name)
        .or_else(|| value_after(&head, "encoding").and_then(charset_by_name))
        .or_else(|| value_after(&head, "charset").and_then(charset_by_name));
    match declared {
        Some(Charset::Utf16Le) => utf16(body, true),
        Some(Charset::Utf16Be) => utf16(body, false),
        Some(Charset::Latin1) => match std::str::from_utf8(body) {
            Ok(s) => s.to_string(),
            Err(_) => body.iter().map(|&b| cp1252(b)).collect(),
        },
        _ => String::from_utf8_lossy(body).into_owned(),
    }
}

/// Collapse every run of whitespace (no-break spaces too) to one space and trim.
pub fn squash(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s
        .split(|c: char| c.is_whitespace() || c == '\u{a0}' || c == '\u{feff}')
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

/// At most `max` chars of `s`, ending in an ellipsis when cut.
pub fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// The longest prefix of `s` of at most `max` bytes that ends on a char boundary.
pub fn clip_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// FNV-1a, 64 bit: the stable key of an article id.
pub fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_by_bom_header_and_declaration() {
        assert_eq!(decode(b"\xef\xbb\xbfhi", ""), "hi");
        assert_eq!(decode(b"\xff\xfeh\x00i\x00", ""), "hi");
        assert_eq!(decode(b"\xfe\xff\x00h\x00i", ""), "hi");
        assert_eq!(
            decode(b"caf\xe9 \x93x\x94", "text/xml; charset=ISO-8859-1"),
            "café “x”"
        );
        assert_eq!(
            decode(
                b"<?xml version='1.0' encoding='windows-1252'?><a>\x80</a>",
                "text/xml"
            ),
            "<?xml version='1.0' encoding='windows-1252'?><a>€</a>"
        );
        assert_eq!(
            decode(b"<meta charset=\"latin1\">\xfc", "text/html"),
            "<meta charset=\"latin1\">ü"
        );
        // Valid UTF-8 mislabelled as Latin-1 stays UTF-8.
        assert_eq!(
            decode("café".as_bytes(), "text/xml; charset=iso-8859-1"),
            "café"
        );
        // Unknown set: lossy UTF-8.
        assert_eq!(
            decode(b"a\xffb", "text/xml; charset=shift_jis"),
            "a\u{fffd}b"
        );
        assert_eq!(decode("plain ✓".as_bytes(), ""), "plain ✓");
    }

    #[test]
    fn helpers() {
        assert_eq!(squash("  a \n\t b\u{a0}c  "), "a b c");
        assert_eq!(squash("\u{a0} x \u{a0}"), "x");
        assert_eq!(ellipsize("hello world", 8), "hello w\u{2026}");
        assert_eq!(ellipsize("short", 8), "short");
        assert_eq!(clip_bytes("héllo", 2), "h");
        assert_eq!(clip_bytes("héllo", 3), "hé");
        assert_ne!(fnv64("a"), fnv64("b"));
        assert_eq!(fnv64(""), 0xcbf2_9ce4_8422_2325);
    }
}
