//! English names of the ISO 639-3 language codes used in the catalogue.

const NAMES: &[(&str, &str)] = &[
    ("afr", "Afrikaans"),
    ("ara", "Arabic"),
    ("ast", "Asturian"),
    ("bre", "Breton"),
    ("bul", "Bulgarian"),
    ("cat", "Catalan"),
    ("ces", "Czech"),
    ("ckb", "Central Kurdish"),
    ("cym", "Welsh"),
    ("dan", "Danish"),
    ("deu", "German"),
    ("ell", "Greek"),
    ("eng", "English"),
    ("epo", "Esperanto"),
    ("est", "Estonian"),
    ("fin", "Finnish"),
    ("fra", "French"),
    ("gla", "Scottish Gaelic"),
    ("gle", "Irish"),
    ("hin", "Hindi"),
    ("hrv", "Croatian"),
    ("hun", "Hungarian"),
    ("ind", "Indonesian"),
    ("isl", "Icelandic"),
    ("ita", "Italian"),
    ("jpn", "Japanese"),
    ("kha", "Khasi"),
    ("kmr", "Northern Kurdish"),
    ("kur", "Kurdish"),
    ("lat", "Latin"),
    ("lit", "Lithuanian"),
    ("mkd", "Macedonian"),
    ("mlg", "Malagasy"),
    ("nld", "Dutch"),
    ("nno", "Norwegian Nynorsk"),
    ("nob", "Norwegian Bokm\u{e5}l"),
    ("nor", "Norwegian"),
    ("oci", "Occitan"),
    ("pol", "Polish"),
    ("por", "Portuguese"),
    ("rom", "Romani"),
    ("ron", "Romanian"),
    ("rus", "Russian"),
    ("san", "Sanskrit"),
    ("slk", "Slovak"),
    ("slv", "Slovenian"),
    ("spa", "Spanish"),
    ("srp", "Serbian"),
    ("swe", "Swedish"),
    ("swh", "Swahili"),
    ("tur", "Turkish"),
    ("ukr", "Ukrainian"),
    ("wol", "Wolof"),
    ("zho", "Chinese"),
];

/// The English name of `code`, or the code itself when unknown.
pub fn name(code: &str) -> &str {
    NAMES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, n)| *n)
        .unwrap_or(code)
}

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert_eq!(super::name("eng"), "English");
        assert_eq!(super::name("zho"), "Chinese");
        assert_eq!(super::name("xyz"), "xyz");
        let mut codes: Vec<_> = super::NAMES.iter().map(|(c, _)| *c).collect();
        let n = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), n);
        assert!(
            super::NAMES.windows(2).all(|w| w[0].0 < w[1].0),
            "keep NAMES sorted"
        );
    }
}
