//! The cards you own, imported from a ManaBox CSV export. No networking here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Largest export read (bytes).
pub const MAX_CSV: u64 = 24 << 20;

/// One printing you own (a row of the export; equal printings are added up).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub name: String,
    /// Set code, as ManaBox writes it ("MH2").
    pub set: String,
    pub set_name: String,
    pub number: String,
    /// "normal", "foil" or "etched".
    pub foil: String,
    pub rarity: String,
    pub qty: u32,
    pub scryfall_id: String,
    pub condition: String,
    pub language: String,
    pub binder: String,
}

impl Entry {
    pub fn is_foil(&self) -> bool {
        !self.foil.is_empty() && self.foil != "normal"
    }

    /// "Modern Horizons 2 · #12 · Rare · Foil".
    pub fn details(&self) -> String {
        let mut v = vec![if self.set_name.is_empty() {
            self.set.to_uppercase()
        } else {
            self.set_name.clone()
        }];
        if !self.number.is_empty() {
            v.push(format!("#{}", self.number));
        }
        v.push(crate::scryfall::capitalised(&self.rarity));
        if self.is_foil() {
            v.push(crate::scryfall::capitalised(&self.foil));
        }
        v.retain(|s| !s.is_empty());
        v.join("  \u{b7}  ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Collection {
    /// Sorted by name, then set and number.
    pub entries: Vec<Entry>,
    /// Name of the file it came from.
    pub source: String,
}

/// CSV text as rows of fields: quoted fields, doubled quotes, commas and line breaks inside
/// quotes, CRLF, a byte-order mark.
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (mut rows, mut row, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                c => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|f| !f.trim().is_empty()));
    rows
}

/// Whether a header row is a ManaBox export's (it names its columns; their order may differ).
fn columns(header: &[String]) -> Option<impl Fn(&[String], &str) -> String> {
    let names: Vec<String> = header.iter().map(|h| h.trim().to_lowercase()).collect();
    let has = |n: &str| names.iter().any(|h| h == n);
    if !(has("name") && has("quantity")) {
        return None;
    }
    Some(move |row: &[String], col: &str| {
        names
            .iter()
            .position(|h| h == col)
            .and_then(|i| row.get(i))
            .map_or(String::new(), |s| s.trim().to_string())
    })
}

impl Collection {
    /// Read a ManaBox export (collection, binder or list). Rows of the same printing and
    /// finish are added up.
    pub fn from_manabox(bytes: &[u8], source: &str) -> Result<Collection, String> {
        let text = String::from_utf8_lossy(bytes);
        let rows = parse_csv(&text);
        let Some((header, rows)) = rows.split_first() else {
            return Err("The file is empty.".into());
        };
        let Some(get) = columns(header) else {
            return Err(
                "This is not a ManaBox export: it has no Name and Quantity columns.".into(),
            );
        };
        let mut entries: Vec<Entry> = Vec::new();
        for r in rows {
            let e = Entry {
                name: get(r, "name"),
                set: get(r, "set code"),
                set_name: get(r, "set name"),
                number: get(r, "collector number"),
                foil: get(r, "foil").to_lowercase(),
                rarity: get(r, "rarity").to_lowercase(),
                qty: get(r, "quantity").parse().unwrap_or(0),
                scryfall_id: get(r, "scryfall id"),
                condition: get(r, "condition"),
                language: get(r, "language"),
                binder: get(r, "binder name"),
            };
            if !e.name.is_empty() && e.qty > 0 {
                entries.push(e);
            }
        }
        if entries.is_empty() {
            return Err("The file lists no cards.".into());
        }
        entries.sort_by_cached_key(|e| {
            (
                e.name.to_lowercase(),
                e.set.to_lowercase(),
                e.number.clone(),
                e.foil.clone(),
                e.scryfall_id.clone(),
            )
        });
        let mut merged: Vec<Entry> = Vec::with_capacity(entries.len());
        for e in entries {
            match merged.last_mut().filter(|m| {
                m.name == e.name
                    && m.set == e.set
                    && m.number == e.number
                    && m.foil == e.foil
                    && m.scryfall_id == e.scryfall_id
            }) {
                Some(m) => m.qty = m.qty.saturating_add(e.qty),
                None => merged.push(e),
            }
        }
        Ok(Collection {
            entries: merged,
            source: source.to_string(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Cards in all (every copy counted).
    pub fn total(&self) -> u64 {
        self.entries.iter().map(|e| e.qty as u64).sum()
    }

    /// Different card names.
    pub fn different(&self) -> usize {
        let mut n = 0;
        let mut last: Option<&str> = None;
        for e in &self.entries {
            if last != Some(e.name.as_str()) {
                n += 1;
                last = Some(&e.name);
            }
        }
        n
    }

    /// Copies owned of the card called `name` (any printing), and how many of them are foil.
    /// A double-faced card is found by its whole name or its front face.
    pub fn owned(&self, name: &str) -> (u32, u32) {
        let front = name.split(" // ").next().unwrap_or(name);
        let mut out = (0, 0);
        for e in self.entries.iter().filter(|e| {
            e.name.eq_ignore_ascii_case(name)
                || e.name
                    .split(" // ")
                    .next()
                    .is_some_and(|f| f.eq_ignore_ascii_case(front))
        }) {
            out.0 += e.qty;
            if e.is_foil() {
                out.1 += e.qty;
            }
        }
        out
    }

    /// Indexes of the entries whose name or set contains every word of `query` (all, if empty).
    pub fn filter(&self, query: &str) -> Vec<u32> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        (0..self.entries.len() as u32)
            .filter(|i| {
                let e = &self.entries[*i as usize];
                let hay = format!("{} {} {}", e.name, e.set_name, e.set).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect()
    }

    pub fn load(path: &Path) -> Collection {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        crate::game::write_atomic(path, &serde_json::to_vec(self).unwrap_or_default());
    }
}

/// A CSV file that looks like a ManaBox export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub path: PathBuf,
    pub size: u64,
}

/// ManaBox exports under `root` (three folders deep, hidden folders left out), newest first.
pub fn find_exports(root: &Path) -> Vec<Export> {
    fn walk(dir: &Path, depth: u8, seen: &mut u32, out: &mut Vec<(std::time::SystemTime, Export)>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            *seen += 1;
            if *seen > 20_000 {
                return;
            }
            let (path, name) = (e.path(), e.file_name().to_string_lossy().to_string());
            let Ok(meta) = e.metadata() else { continue };
            if name.starts_with('.') {
                continue;
            }
            if meta.is_dir() {
                if depth > 0 {
                    walk(&path, depth - 1, seen, out);
                }
            } else if name.to_lowercase().ends_with(".csv")
                && meta.len() <= MAX_CSV
                && looks_like_manabox(&path)
            {
                out.push((
                    meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                    Export {
                        path,
                        size: meta.len(),
                    },
                ));
            }
        }
    }
    let (mut out, mut seen) = (Vec::new(), 0);
    walk(root, 3, &mut seen, &mut out);
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.path.cmp(&b.1.path)));
    out.into_iter().map(|(_, e)| e).take(40).collect()
}

fn looks_like_manabox(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 600];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let text = String::from_utf8_lossy(&head[..n]);
    let first = text.lines().next().unwrap_or("");
    parse_csv(first)
        .first()
        .is_some_and(|h| columns(h).is_some())
}

/// 12345 as "12,345".
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "\u{feff}Name,Set code,Set name,Collector number,Foil,Rarity,Quantity,ManaBox ID,Scryfall ID,Purchase price,Misprint,Altered,Condition,Language,Purchase price currency\r\n\
        Lightning Bolt,M11,Magic 2011,149,normal,common,3,1,00000004-0000-4000-8000-000000000004,1.2,false,false,near_mint,en,USD\r\n\
        \"Jace, the Mind Sculptor\",WWK,Worldwake,31,foil,mythic,1,2,00000003-0000-4000-8000-000000000003,300,false,false,near_mint,en,USD\r\n\
        Lightning Bolt,M11,Magic 2011,149,normal,common,1,1,00000004-0000-4000-8000-000000000004,1.2,false,false,lightly_played,en,USD\r\n\
        Lightning Bolt,2XM,Double Masters,129,foil,uncommon,2,3,aaaa,2,false,false,near_mint,en,USD\r\n\
        \"Say \"\"hi\"\"\",TST,Test,1,normal,rare,0,4,bbbb,,false,false,near_mint,en,USD\r\n";

    #[test]
    fn manabox_export_is_read_and_added_up() {
        let c = Collection::from_manabox(CSV.as_bytes(), "ManaBox_Collection.csv").unwrap();
        let rows: Vec<(&str, &str, u32, bool)> = c
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.set.as_str(), e.qty, e.is_foil()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Jace, the Mind Sculptor", "WWK", 1, true),
                ("Lightning Bolt", "2XM", 2, true),
                ("Lightning Bolt", "M11", 4, false)
            ]
        );
        assert_eq!((c.total(), c.different()), (7, 2));
        assert_eq!(c.owned("lightning bolt"), (6, 2));
        assert_eq!(c.owned("Jace, the Mind Sculptor // Nothing"), (1, 1));
        assert_eq!(c.owned("Black Lotus"), (0, 0));
        assert_eq!(
            c.entries[0].details(),
            "Worldwake  \u{b7}  #31  \u{b7}  Mythic  \u{b7}  Foil"
        );
        assert_eq!(c.filter("bolt double"), [1]);
        assert_eq!(c.filter("").len(), 3);
    }

    #[test]
    fn columns_in_any_order_and_binder_exports() {
        let csv = "Binder Name,Binder Type,Quantity,Name,Set code\nTrades,binder,2,Sol Ring,C21\n";
        let c = Collection::from_manabox(csv.as_bytes(), "b.csv").unwrap();
        assert_eq!(
            (
                c.entries[0].name.as_str(),
                c.entries[0].qty,
                c.entries[0].binder.as_str()
            ),
            ("Sol Ring", 2, "Trades")
        );
    }

    #[test]
    fn other_files_are_refused() {
        assert!(Collection::from_manabox(b"a,b,c\n1,2,3\n", "x.csv")
            .unwrap_err()
            .contains("not a ManaBox export"));
        assert!(Collection::from_manabox(b"", "x.csv").is_err());
        assert!(Collection::from_manabox(b"Name,Quantity\n", "x.csv")
            .unwrap_err()
            .contains("no cards"));
    }

    #[test]
    fn csv_quotes_and_line_breaks() {
        assert_eq!(
            parse_csv("a,\"b,c\",\"d\ne\"\n\n1,,\"x\"\"y\""),
            [vec!["a", "b,c", "d\ne"], vec!["1", "", "x\"y"]]
        );
    }

    #[test]
    fn exports_are_found_and_saved_collection_comes_back() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("Downloads/sub")).unwrap();
        std::fs::create_dir_all(d.path().join(".hidden")).unwrap();
        std::fs::write(d.path().join("Downloads/sub/ManaBox_Collection.csv"), CSV).unwrap();
        std::fs::write(d.path().join("Downloads/other.csv"), "x,y\n1,2\n").unwrap();
        std::fs::write(d.path().join(".hidden/a.csv"), CSV).unwrap();
        std::fs::write(d.path().join("notes.txt"), CSV).unwrap();
        let found = find_exports(d.path());
        assert_eq!(found.len(), 1);
        assert!(found[0]
            .path
            .ends_with("Downloads/sub/ManaBox_Collection.csv"));
        let c = Collection::from_manabox(&std::fs::read(&found[0].path).unwrap(), "f").unwrap();
        c.save(&d.path().join("c.json"));
        assert_eq!(Collection::load(&d.path().join("c.json")), c);
        assert!(Collection::load(&d.path().join("none.json")).is_empty());
    }

    #[test]
    fn thousands() {
        assert_eq!(
            (
                grouped(7).as_str(),
                grouped(1234).as_str(),
                grouped(1234567).as_str()
            ),
            ("7", "1,234", "1,234,567")
        );
    }
}
