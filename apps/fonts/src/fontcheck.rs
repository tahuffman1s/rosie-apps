//! Sanity check that a downloaded file really is a usable font.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontInfo {
    pub family: String,
    pub glyphs: u16,
    pub variable: bool,
}

/// Memory-maps `path` (no heap copy) and parses it.
pub fn check(path: &Path) -> Result<FontInfo, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len == 0 {
        return Err("the file is empty".into());
    }
    // SAFETY: read-only map of a file we just downloaded; nothing else truncates it.
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| e.to_string())?;
    check_bytes(&map)
}

pub fn check_bytes(data: &[u8]) -> Result<FontInfo, String> {
    let face = ttf_parser::Face::parse(data, 0).map_err(|e| format!("not a font file ({e})"))?;
    let glyphs = face.number_of_glyphs();
    if glyphs == 0 {
        return Err("the font has no glyphs".into());
    }
    use ttf_parser::name_id;
    let find = |id: u16| {
        face.names()
            .into_iter()
            .filter(|n| n.name_id == id)
            .find_map(|n| n.to_string())
            .filter(|s| !s.trim().is_empty())
    };
    let family = find(name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| find(name_id::FAMILY))
        .unwrap_or_default();
    Ok(FontInfo {
        family,
        glyphs,
        variable: face.is_variable(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitter_passes() {
        let Some(p) = crate::testutil::bitter() else {
            return;
        };
        let info = check(&p).unwrap();
        assert_eq!(info.family, "Bitter");
        assert!(info.glyphs > 100);
    }

    #[test]
    fn random_bytes_fail() {
        let junk: Vec<u8> = (0..4096u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        assert!(check_bytes(&junk).is_err());
        assert!(check_bytes(b"").is_err());
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.ttf");
        std::fs::write(&p, &junk).unwrap();
        assert!(check(&p).is_err());
        std::fs::write(&p, b"").unwrap();
        assert!(check(&p).is_err());
    }
}
