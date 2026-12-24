//! The list of files Kiwix offers (Kiwix's library, an OPDS feed): what there is in a
//! language for a project, how large it is and where it is downloaded from.

use crate::markup::{parse_xml, Node};
use crate::store;

pub const HOST: &str = "https://opds.library.kiwix.org";
/// Entries asked for at a time.
pub const PAGE: usize = 200;

/// The wikis that are made into ZIM files the same way (and so read well here).
pub const PROJECTS: [(&str, &str); 8] = [
    ("wikipedia", "Wikipedia"),
    ("wiktionary", "Wiktionary"),
    ("wikivoyage", "Wikivoyage"),
    ("wikibooks", "Wikibooks"),
    ("wikiquote", "Wikiquote"),
    ("wikisource", "Wikisource"),
    ("wikiversity", "Wikiversity"),
    ("wikinews", "Wikinews"),
];

/// Languages offered before the list from Kiwix has arrived (or when it cannot be had):
/// those the reader's fonts can show (Latin, Cyrillic and Greek writing).
pub const LANGUAGES: [(&str, &str); 30] = [
    ("eng", "English"),
    ("deu", "Deutsch"),
    ("fra", "Français"),
    ("spa", "Español"),
    ("ita", "Italiano"),
    ("por", "Português"),
    ("nld", "Nederlands"),
    ("pol", "Polski"),
    ("rus", "Русский"),
    ("ukr", "Українська"),
    ("swe", "Svenska"),
    ("nor", "Norsk"),
    ("dan", "Dansk"),
    ("fin", "Suomi"),
    ("ces", "Čeština"),
    ("slk", "Slovenčina"),
    ("hun", "Magyar"),
    ("ron", "Română"),
    ("bul", "Български"),
    ("srp", "Српски"),
    ("hrv", "Hrvatski"),
    ("slv", "Slovenščina"),
    ("ell", "Ελληνικά"),
    ("tur", "Türkçe"),
    ("cat", "Català"),
    ("eus", "Euskara"),
    ("lat", "Latina"),
    ("epo", "Esperanto"),
    ("ind", "Bahasa Indonesia"),
    ("vie", "Tiếng Việt"),
];

pub fn project_name(code: &str) -> &'static str {
    PROJECTS
        .iter()
        .find(|(c, _)| *c == code)
        .map_or("Wikipedia", |(_, n)| n)
}

/// A language Kiwix has files in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    /// ISO 639-3 ("eng").
    pub code: String,
    pub name: String,
    /// Files in it, over all projects.
    pub count: u32,
}

pub fn builtin_languages() -> Vec<Language> {
    LANGUAGES
        .iter()
        .map(|(c, n)| Language {
            code: c.to_string(),
            name: n.to_string(),
            count: 0,
        })
        .collect()
}

pub fn language_name(langs: &[Language], code: &str) -> String {
    langs
        .iter()
        .find(|l| l.code == code)
        .map(|l| l.name.clone())
        .or_else(|| {
            LANGUAGES
                .iter()
                .find(|(c, _)| *c == code)
                .map(|(_, n)| n.to_string())
        })
        .unwrap_or_else(|| code.to_string())
}

/// One file that can be downloaded.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Edition {
    pub title: String,
    pub summary: String,
    /// "wikipedia_en_top"
    pub name: String,
    /// "mini", "nopic", "maxi" or nothing.
    pub flavour: String,
    /// "2024-06-18"
    pub date: String,
    pub articles: u64,
    pub media: u64,
    pub size: u64,
    /// The address of the file itself.
    pub url: String,
}

impl Edition {
    /// The name the file is saved under.
    pub fn file_name(&self) -> String {
        let last = self.url.rsplit('/').next().unwrap_or("");
        let clean: String = last
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            .collect();
        if clean.to_ascii_lowercase().ends_with(".zim") && clean.len() > 4 {
            clean
        } else {
            format!(
                "{}.zim",
                if self.name.is_empty() {
                    "wiki"
                } else {
                    &self.name
                }
            )
        }
    }

    /// Whether storage that holds files of at most `limit` bytes can hold this one at all.
    pub fn fits(&self, limit: u64) -> bool {
        self.size <= limit
    }

    /// Whether storage formatted as FAT32 (the reader's own, most cards) can hold it.
    pub fn fits_storage(&self) -> bool {
        self.fits(store::MAX_FILE)
    }

    /// "Introductions only  ·  312 MB  ·  June 2024"
    pub fn facts(&self) -> String {
        let mut parts = Vec::new();
        let f = store::flavour(&self.flavour);
        if !f.is_empty() {
            parts.push(f.to_string());
        }
        parts.push(store::size_text(self.size));
        if let Some(d) = store::month_year(&self.date) {
            parts.push(d);
        }
        parts.join("  \u{b7}  ")
    }
}

/// The address of the list for a language and a project, from entry `start` on.
pub fn entries_url(lang: &str, project: &str, start: usize) -> String {
    let safe = |s: &str| {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect::<String>()
    };
    format!(
        "{HOST}/catalog/v2/entries?lang={}&category={}&count={PAGE}&start={start}",
        safe(lang),
        safe(project)
    )
}

pub fn languages_url() -> String {
    format!("{HOST}/catalog/v2/languages")
}

fn text(n: &Node, name: &str) -> String {
    n.child_text(name)
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// A page of the list: its entries and how many the whole list has (when the feed says).
pub fn parse_entries(xml: &str) -> Option<(Vec<Edition>, Option<usize>)> {
    let feed = parse_xml(xml).filter(|n| n.name == "feed")?;
    let total = feed
        .child_text("totalresults")
        .or_else(|| feed.child_text("opensearch:totalresults"))
        .and_then(|t| t.trim().parse().ok());
    let mut out = Vec::new();
    for e in feed.all("entry") {
        // The file is the link of type application/x-zim; Kiwix gives the address of its
        // metalink (a list of mirrors), which is the file's own address plus ".meta4".
        let Some(link) = e.all("link").find(|l| {
            l.attr("type")
                .is_some_and(|t| t.starts_with("application/x-zim"))
        }) else {
            continue;
        };
        let href = link.attr("href").unwrap_or("").trim();
        let url = href.strip_suffix(".meta4").unwrap_or(href).to_string();
        if !url.starts_with("https://") {
            continue;
        }
        let num = |name: &str| text(e, name).parse::<u64>().unwrap_or(0);
        let date = text(e, "dc:issued");
        let date = if date.is_empty() {
            text(e, "updated")
        } else {
            date
        };
        out.push(Edition {
            title: text(e, "title"),
            summary: text(e, "summary"),
            name: text(e, "name"),
            flavour: text(e, "flavour"),
            date: date.chars().take(10).collect(),
            articles: num("articlecount"),
            media: num("mediacount"),
            size: link
                .attr("length")
                .and_then(|l| l.trim().parse().ok())
                .unwrap_or(0),
            url,
        });
    }
    Some((out, total))
}

/// Whether the reader's fonts can show a text (Latin, Greek and Cyrillic writing).
pub fn showable(s: &str) -> bool {
    s.chars()
        .all(|c| matches!(c as u32, 0x20..=0x52f | 0x1e00..=0x1fff | 0x2010..=0x2027))
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The languages Kiwix has files in, those with the most first. Languages in a writing the
/// reader has no font for are left out: their articles could not be shown either.
pub fn parse_languages(xml: &str) -> Option<Vec<Language>> {
    let feed = parse_xml(xml).filter(|n| n.name == "feed")?;
    let mut out: Vec<Language> = feed
        .all("entry")
        .filter_map(|e| {
            let code = text(e, "dc:language");
            let name = capitalised(text(e, "title").trim());
            (!code.is_empty() && !name.is_empty() && showable(&name)).then(|| Language {
                code,
                name,
                count: text(e, "thr:count").parse().unwrap_or(0),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let mut seen = std::collections::HashSet::new();
    out.retain(|l| seen.insert(l.code.clone()));
    (!out.is_empty()).then_some(out)
}

/// The list in the order it is shown: smallest first, so what fits the reader comes first.
pub fn sort(list: &mut [Edition]) {
    list.sort_by(|a, b| (a.size, &a.name).cmp(&(b.size, &b.name)));
}

/// The checksum in a `.sha256` file ("<64 hex digits>  name.zim").
pub fn parse_sha256(text: &str) -> Option<String> {
    let h = text.split_whitespace().next()?.to_ascii_lowercase();
    (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const FEED: &str = include_str!("../tests/fixtures/entries.xml");

    #[test]
    fn the_list_is_read() {
        let (list, total) = parse_entries(FEED).unwrap();
        assert_eq!(total, Some(10));
        assert_eq!(list.len(), 10);
        let e = &list[0];
        assert_eq!(e.title, "Wikipedia");
        assert_eq!(
            (e.name.as_str(), e.flavour.as_str()),
            ("wikipedia_en_all", "maxi")
        );
        assert_eq!(
            e.url,
            "https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_all_maxi_2026-08.zim"
        );
        assert_eq!(e.file_name(), "wikipedia_en_all_maxi_2026-08.zim");
        assert_eq!(e.size, 127_418_088_448);
        assert!(!e.fits_storage());
        assert_eq!(e.date, "2026-08-25");
        assert_eq!(e.articles, 21_673_012);
        let mut list = list;
        sort(&mut list);
        assert_eq!(
            (list[0].name.as_str(), list[0].summary.is_empty()),
            ("wikipedia_en_climate-change", false)
        );
        assert_eq!(
            list[0].facts(),
            "Introductions only  \u{b7}  12 MB  \u{b7}  October 2026"
        );
        assert!(list[0].fits_storage());
        assert_eq!(list.iter().filter(|e| !e.fits_storage()).count(), 2);
        assert!(parse_entries("<html><body>no</body></html>").is_none());
    }

    #[test]
    fn languages_and_addresses() {
        let langs = parse_languages(include_str!("../tests/fixtures/languages.xml")).unwrap();
        // Most files first; Arabic, Japanese and Chinese cannot be shown and are left out.
        assert_eq!(
            langs.iter().map(|l| l.code.as_str()).collect::<Vec<_>>(),
            ["eng", "fra", "spa", "por", "ita", "rus", "deu", "pol", "ell", "nld", "ukr", "swe"]
        );
        assert_eq!(langs[0].count, 1332);
        assert_eq!(language_name(&langs, "fra"), "Fran\u{e7}ais");
        assert_eq!(language_name(&[], "pol"), "Polski");
        assert_eq!(language_name(&[], "xyz"), "xyz");
        assert_eq!(entries_url("eng", "wikipedia", 200), "https://opds.library.kiwix.org/catalog/v2/entries?lang=eng&category=wikipedia&count=200&start=200");
        assert_eq!(entries_url("e&x=1", "wiki pedia", 0), "https://opds.library.kiwix.org/catalog/v2/entries?lang=ex1&category=wikipedia&count=200&start=0");
        let h = "9F86D081884C7D659A2FEAA0C55AD015A3BF4F1B2B0B822CD15D6C15B0F00A08";
        assert_eq!(
            parse_sha256(&format!("{h}  wikipedia_en_100.zim\n")).unwrap(),
            h.to_lowercase()
        );
        assert!(parse_sha256("<html>").is_none());
        assert_eq!(
            Edition {
                url: "https://x/y/".into(),
                name: "abc".into(),
                ..Default::default()
            }
            .file_name(),
            "abc.zim"
        );
    }
}
