//! Case-insensitive full-text search over the notes tree.

use crate::store::NoteStore;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// 1-based line number.
    pub line: usize,
    /// 0-based char column of the match in the line.
    pub col: usize,
    /// Trimmed excerpt of the line around the match, with "..." where cut.
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// Path relative to the notes root.
    pub path: String,
    pub title: String,
    pub matches: Vec<Match>,
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Char columns of every non-overlapping case-insensitive occurrence of `needle` in `line`.
pub fn find_in_line(line: &str, needle: &str) -> Vec<usize> {
    let h: Vec<char> = line.chars().map(fold).collect();
    let n: Vec<char> = needle.chars().map(fold).collect();
    let mut out = Vec::new();
    if n.is_empty() || h.len() < n.len() {
        return out;
    }
    let mut i = 0;
    while i + n.len() <= h.len() {
        if h[i..i + n.len()] == n[..] {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Excerpt of at most about `max` chars around the match.
pub fn snippet(line: &str, col: usize, qlen: usize, max: usize) -> String {
    let chars: Vec<char> = line.chars().collect();
    let max = max.max(qlen);
    if chars.len() <= max {
        return line.trim().to_string();
    }
    let ctx = (max - qlen) / 2;
    let start = col.saturating_sub(ctx);
    let end = (start + max).min(chars.len());
    let start = end.saturating_sub(max).min(start);
    let mut s: String = chars[start..end]
        .iter()
        .collect::<String>()
        .trim()
        .to_string();
    if start > 0 {
        s.insert_str(0, "...");
    }
    if end < chars.len() {
        s.push_str("...");
    }
    s
}

/// Matches within one text. At most `per_note` are returned.
pub fn search_text(text: &str, query: &str, per_note: usize) -> Vec<Match> {
    let qlen = query.chars().count();
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        for col in find_in_line(line, query) {
            if out.len() >= per_note {
                return out;
            }
            out.push(Match {
                line: i + 1,
                col,
                snippet: snippet(line, col, qlen, 70),
            });
        }
    }
    out
}

/// Search all notes in the store. Notes whose title matches but whose body does not are
/// still returned (with no line matches). Results keep the store's recency order.
pub fn search(store: &NoteStore, query: &str, per_note: usize) -> Vec<SearchHit> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for info in store.list(crate::store::Sort::Modified).unwrap_or_default() {
        let Ok(text) = store.read(&info.path) else {
            continue;
        };
        let matches = search_text(&text, q, per_note);
        if !matches.is_empty() || !find_in_line(&info.title, q).is_empty() {
            hits.push(SearchHit {
                path: info.path,
                title: info.title,
                matches,
            });
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_cols() {
        assert_eq!(find_in_line("Hello hello HELLO", "hello"), vec![0, 6, 12]);
        assert_eq!(find_in_line("aaaa", "aa"), vec![0, 2]);
        assert_eq!(find_in_line("ÉCOLE école", "école"), vec![0, 6]);
        assert!(find_in_line("abc", "").is_empty());
        assert!(find_in_line("ab", "abc").is_empty());
    }

    #[test]
    fn snippets() {
        assert_eq!(snippet("  short line  ", 2, 5, 70), "short line");
        let long = format!("{}needle{}", "a".repeat(100), "b".repeat(100));
        let s = snippet(&long, 100, 6, 40);
        assert!(s.starts_with("...") && s.ends_with("..."));
        assert!(s.contains("needle"));
        assert!(s.chars().count() <= 46);
        let at_start = snippet(&format!("needle{}", "b".repeat(100)), 0, 6, 40);
        assert!(at_start.starts_with("needle") && at_start.ends_with("..."));
    }

    #[test]
    fn text_matches_lines() {
        let m = search_text("one\nTwo apple\nthree\napple apple", "APPLE", 10);
        assert_eq!(
            m.iter().map(|x| (x.line, x.col)).collect::<Vec<_>>(),
            vec![(2, 4), (4, 0), (4, 6)]
        );
        assert_eq!(search_text("x x x", "x", 2).len(), 2);
    }

    #[test]
    fn store_search() {
        let d = tempfile::tempdir().unwrap();
        let s = NoteStore::new(d.path());
        s.create(
            "Groceries",
            "md",
            None,
            "# Groceries\nmilk\nEggs and Milk\n",
        )
        .unwrap();
        s.create("Other", "txt", None, "nothing here").unwrap();
        s.create("Milk run", "md", None, "# Milk run\n").unwrap();
        let hits = search(&s, "milk", 5);
        assert_eq!(hits.len(), 2);
        let g = hits.iter().find(|h| h.title == "Groceries").unwrap();
        assert_eq!(g.matches.len(), 2);
        assert_eq!(g.matches[0].line, 2);
        assert!(search(&s, "  ", 5).is_empty());
        assert!(search(&s, "zzz", 5).is_empty());
    }
}
