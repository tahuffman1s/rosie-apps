//! The catalogue of downloadable dictionaries (`catalogue.json`).
//!
//! The app ships one (`catalogue.json` next to `Cargo.toml`, built on the computer by
//! `dict-catalogue` from `catalogue.src.toml`) and may replace it with a newer signed copy
//! published with the rosie-apps releases (see `refresh`). Every entry pins its file by URL,
//! size and SHA-256.

use serde::{Deserialize, Serialize};

/// The catalogue the app was built with.
pub const BUILTIN: &str = include_str!("../catalogue.json");

/// How a source file is packed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    /// A `.tar.xz` holding one StarDict dictionary (`.ifo`, `.idx[.gz]`, `.dict[.dz]`,
    /// optional `.syn[.gz]`) and licence files (FreeDict).
    StardictTarXz,
    /// The same as a `.tar.gz`.
    StardictTarGz,
    /// A Debian `.deb` with a dictd database (`usr/share/dictd/<name>.index` +
    /// `<name>.dict.dz`) and `usr/share/doc/<pkg>/copyright`; converted to StarDict.
    DictdDeb,
}

impl Format {
    /// File name suffix of a download in this format.
    pub fn suffix(self) -> &'static str {
        match self {
            Format::StardictTarXz => "tar.xz",
            Format::StardictTarGz => "tar.gz",
            Format::DictdDeb => "deb",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Catalogue {
    /// Always 1.
    pub format: u32,
    /// Grows with every published change; a refreshed catalogue is used only if higher.
    pub version: u32,
    /// RFC 3339 UTC.
    #[serde(default)]
    pub generated: String,
    pub dictionaries: Vec<Entry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    /// `[a-z0-9-]`, 3..64 chars; also the install folder name and file base name.
    pub id: String,
    /// The dictionary's own title (`bookname`).
    pub name: String,
    /// ISO 639-3 code of the headword language.
    pub from: String,
    /// ISO 639-3 code of the definitions; equal to `from` for a monolingual dictionary.
    pub to: String,
    /// Short description: "WordNet 3.0 (Princeton)", "FreeDict + WikDict (Wiktionary)".
    #[serde(default)]
    pub description: String,
    /// Who publishes the file ("FreeDict", "Debian").
    pub source: String,
    /// The dictionary's own version or date.
    pub edition: String,
    pub format: Format,
    /// HTTPS URLs of the same file, tried in order.
    pub urls: Vec<String>,
    /// Bytes of the download.
    pub size: u64,
    /// Lowercase hex SHA-256 of the download.
    pub sha256: String,
    /// Bytes on the device once installed.
    pub installed_size: u64,
    /// Headwords (entries in the index).
    pub words: u64,
    /// SPDX identifier (or expression) of the licence.
    pub licence: String,
    pub licence_url: String,
    /// The attribution the licence asks for, shown in the app and written beside the files.
    pub attribution: String,
    #[serde(default)]
    pub homepage: String,
    /// A headword known to be in the dictionary, used to check an install and to prefill the
    /// test lookup.
    pub sample: String,
}

impl Entry {
    pub fn monolingual(&self) -> bool {
        self.from == self.to
    }

    /// The archive's file name in the downloads folder.
    pub fn file_name(&self) -> String {
        format!(
            "{}-{}.{}",
            self.id,
            sanitize_edition(&self.edition),
            self.format.suffix()
        )
    }

    /// "English", "English → Swedish".
    pub fn languages(&self) -> String {
        if self.monolingual() {
            crate::lang::name(&self.from).to_string()
        } else {
            format!(
                "{} \u{2192} {}",
                crate::lang::name(&self.from),
                crate::lang::name(&self.to)
            )
        }
    }

    fn check(&self) -> Result<(), String> {
        let id_ok = (3..=64).contains(&self.id.len())
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !self.id.starts_with('-');
        if !id_ok {
            return Err(format!("bad id {:?}", self.id));
        }
        let e = |m: &str| Err(format!("{}: {m}", self.id));
        if self.name.trim().is_empty() {
            return e("empty name");
        }
        for l in [&self.from, &self.to] {
            if !(2..=3).contains(&l.len()) || !l.bytes().all(|b| b.is_ascii_lowercase()) {
                return e("bad language code");
            }
        }
        if self.urls.is_empty()
            || !self
                .urls
                .iter()
                .all(|u| u.starts_with("https://") && !u.contains(char::is_whitespace))
        {
            return e("urls must be https");
        }
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return e("sha256 must be 64 lowercase hex digits");
        }
        if self.size == 0 || self.installed_size == 0 {
            return e("sizes must be set");
        }
        if self.licence.trim().is_empty() || self.attribution.trim().is_empty() {
            return e("licence and attribution are required");
        }
        if self.edition.is_empty() || self.edition.len() > 40 {
            return e("bad edition");
        }
        Ok(())
    }
}

fn sanitize_edition(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl Catalogue {
    /// Parses and checks a catalogue: format 1, valid entries, unique ids. Invalid entries
    /// are an error for the whole file (it is generated and signed, so damage means a bug).
    pub fn parse(json: &[u8]) -> Result<Catalogue, String> {
        let c: Catalogue = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        if c.format != 1 {
            return Err(format!("unknown catalogue format {}", c.format));
        }
        let mut ids = std::collections::HashSet::new();
        for d in &c.dictionaries {
            d.check()?;
            if !ids.insert(d.id.as_str()) {
                return Err(format!("duplicate id {}", d.id));
            }
        }
        Ok(c)
    }

    pub fn builtin() -> Catalogue {
        Catalogue::parse(BUILTIN.as_bytes()).expect("the built-in catalogue is valid")
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.dictionaries.iter().find(|d| d.id == id)
    }

    /// Languages with at least one dictionary: (code, dictionaries), by display name with
    /// English first.
    pub fn languages(&self) -> Vec<(String, usize)> {
        let mut m: std::collections::BTreeMap<&str, usize> = Default::default();
        for d in &self.dictionaries {
            *m.entry(&d.from).or_default() += 1;
            if d.to != d.from {
                *m.entry(&d.to).or_default() += 1;
            }
        }
        let mut v: Vec<(String, usize)> = m.into_iter().map(|(k, n)| (k.to_string(), n)).collect();
        v.sort_by_key(|(k, _)| (k != "eng", crate::lang::name(k).to_lowercase()));
        v
    }

    /// The dictionaries involving `lang`: monolingual first, then from `lang`, then into it;
    /// each group by the other language's name.
    pub fn for_language(&self, lang: &str) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self
            .dictionaries
            .iter()
            .filter(|d| d.from == lang || d.to == lang)
            .collect();
        v.sort_by_key(|d| {
            let group = if d.monolingual() {
                0
            } else if d.from == lang {
                1
            } else {
                2
            };
            let other = if d.from == lang { &d.to } else { &d.from };
            (
                group,
                crate::lang::name(other).to_lowercase(),
                d.name.to_lowercase(),
            )
        });
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, from: &str, to: &str) -> Entry {
        Entry {
            id: id.into(),
            name: format!("{id} dictionary"),
            from: from.into(),
            to: to.into(),
            description: String::new(),
            source: "Test".into(),
            edition: "1.0".into(),
            format: Format::StardictTarXz,
            urls: vec![format!("https://example.org/{id}.tar.xz")],
            size: 10,
            sha256: "a".repeat(64),
            installed_size: 20,
            words: 3,
            licence: "CC-BY-SA-4.0".into(),
            licence_url: "https://creativecommons.org/licenses/by-sa/4.0/".into(),
            attribution: "Someone".into(),
            homepage: String::new(),
            sample: "word".into(),
        }
    }

    fn json(entries: Vec<Entry>) -> Vec<u8> {
        serde_json::to_vec(&Catalogue {
            format: 1,
            version: 3,
            generated: "2026-12-10T00:00:00Z".into(),
            dictionaries: entries,
        })
        .unwrap()
    }

    #[test]
    fn builtin_parses_and_is_sane() {
        let c = Catalogue::builtin();
        assert!(c.dictionaries.len() >= 10, "{}", c.dictionaries.len());
        assert!(c.get("wordnet").is_some());
        for d in &c.dictionaries {
            assert!(!d.sample.is_empty(), "{}", d.id);
            assert_ne!(
                crate::lang::name(&d.from),
                d.from.as_str(),
                "no name for {}",
                d.from
            );
            assert_ne!(
                crate::lang::name(&d.to),
                d.to.as_str(),
                "no name for {}",
                d.to
            );
        }
    }

    #[test]
    fn parse_round_trip_and_format_names() {
        let mut d = entry("deb-thing", "eng", "eng");
        d.format = Format::DictdDeb;
        let c = Catalogue::parse(&json(vec![d.clone(), entry("eng-swe", "eng", "swe")])).unwrap();
        assert_eq!(c.version, 3);
        assert_eq!(c.dictionaries[0], d);
        assert!(String::from_utf8(json(vec![d]))
            .unwrap()
            .contains("\"dictd-deb\""));
        assert_eq!(c.get("eng-swe").unwrap().file_name(), "eng-swe-1.0.tar.xz");
    }

    #[test]
    fn rejects_bad_entries() {
        type Damage = Box<dyn Fn(&mut Entry)>;
        let bad: Vec<(&str, Damage)> = vec![
            ("id with slash", Box::new(|e| e.id = "../x".into())),
            ("uppercase id", Box::new(|e| e.id = "ABC".into())),
            (
                "http url",
                Box::new(|e| e.urls = vec!["http://example.org/x".into()]),
            ),
            ("no url", Box::new(|e| e.urls.clear())),
            ("short sha", Box::new(|e| e.sha256 = "abc".into())),
            ("upper sha", Box::new(|e| e.sha256 = "A".repeat(64))),
            ("zero size", Box::new(|e| e.size = 0)),
            ("no licence", Box::new(|e| e.licence.clear())),
            ("no attribution", Box::new(|e| e.attribution = " ".into())),
            ("bad lang", Box::new(|e| e.from = "English".into())),
        ];
        for (what, f) in bad {
            let mut e = entry("abc", "eng", "deu");
            f(&mut e);
            assert!(Catalogue::parse(&json(vec![e])).is_err(), "{what} accepted");
        }
        assert!(
            Catalogue::parse(&json(vec![
                entry("abc", "eng", "deu"),
                entry("abc", "eng", "fra")
            ]))
            .is_err(),
            "duplicate id"
        );
        assert!(Catalogue::parse(b"{not json").is_err());
        let mut v: serde_json::Value = serde_json::from_slice(&json(vec![])).unwrap();
        v["format"] = 2.into();
        assert!(Catalogue::parse(&serde_json::to_vec(&v).unwrap()).is_err());
    }

    #[test]
    fn languages_and_grouping() {
        let c = Catalogue::parse(&json(vec![
            entry("deu-eng", "deu", "eng"),
            entry("eng-deu", "eng", "deu"),
            entry("wordnet", "eng", "eng"),
            entry("fra-deu", "fra", "deu"),
        ]))
        .unwrap();
        let langs: Vec<_> = c
            .languages()
            .into_iter()
            .map(|(k, n)| format!("{k}:{n}"))
            .collect();
        assert_eq!(langs, ["eng:3", "fra:1", "deu:3"]);
        let ids: Vec<_> = c
            .for_language("deu")
            .iter()
            .map(|d| d.id.as_str())
            .collect();
        assert_eq!(ids, ["deu-eng", "eng-deu", "fra-deu"]);
        assert_eq!(
            c.get("eng-deu").unwrap().languages(),
            "English \u{2192} German"
        );
    }
}
