//! The meaning of a word, from the dictionaries the Dictionaries app installs (StarDict
//! files under `<books>/dictionaries`). English-to-English ones only, best first.

use std::path::Path;

/// Parts of the names of the dictionaries that explain English words in English, best first.
const WANTED: [&str; 2] = ["wordnet", "collaborative international dictionary"];
/// Longest meaning shown, in characters.
const MAX_CHARS: usize = 420;

/// A word's meaning and the dictionary it is from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meaning {
    pub text: String,
    pub source: String,
}

/// Whether there is a dictionary to look words up in.
pub fn available(books: &Path) -> bool {
    !dictionaries(books).is_empty()
}

fn dictionaries(books: &Path) -> Vec<(usize, std::path::PathBuf)> {
    let mut found: Vec<(usize, std::path::PathBuf)> = rosie_dict::find(&books.join("dictionaries"))
        .into_iter()
        .filter_map(|ifo| {
            let name = rosie_dict::info(&ifo).ok()?.name.to_lowercase();
            WANTED
                .iter()
                .position(|w| name.contains(w))
                .map(|rank| (rank, ifo))
        })
        .collect();
    found.sort();
    found
}

/// Look `word` up. `None`: no dictionary has it (or there is none).
pub fn define(books: &Path, word: &str) -> Option<Meaning> {
    for (_, ifo) in dictionaries(books) {
        let Ok(dict) = rosie_dict::Dictionary::open(&ifo) else {
            continue;
        };
        let Ok(Some(def)) = dict.define(word) else {
            continue;
        };
        let Some(entry) = def.entries.first() else {
            continue;
        };
        let text = tidy(&entry.text, word);
        if !text.is_empty() {
            return Some(Meaning {
                text,
                source: dict.name.clone(),
            });
        }
    }
    None
}

/// One paragraph of at most `MAX_CHARS`: the article without a first line that only repeats
/// the word, cut at a word boundary.
fn tidy(text: &str, word: &str) -> String {
    let mut lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() > 1 && lines[0].eq_ignore_ascii_case(word) {
        lines.remove(0);
    }
    let all = lines.join(" ");
    if all.chars().count() <= MAX_CHARS {
        return all;
    }
    let cut: String = all.chars().take(MAX_CHARS).collect();
    let cut = cut.rfind(' ').map_or(cut.as_str(), |i| &cut[..i]);
    format!("{}\u{2026}", cut.trim_end_matches([',', ';', ':', ' ']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meanings_are_tidied() {
        assert_eq!(
            tidy(
                "crane\n  n 1: a large bird\n\n2: a lifting machine",
                "crane"
            ),
            "n 1: a large bird 2: a lifting machine"
        );
        assert_eq!(tidy("crane", "crane"), "crane");
        let long = "word ".repeat(200);
        let t = tidy(&long, "x");
        assert!(
            t.chars().count() <= MAX_CHARS + 1 && t.ends_with("word\u{2026}"),
            "{t}"
        );
    }

    #[test]
    fn without_dictionaries_there_is_no_meaning() {
        let d = tempfile::tempdir().unwrap();
        assert!(!available(d.path()));
        assert_eq!(define(d.path(), "crane"), None);
    }
}
