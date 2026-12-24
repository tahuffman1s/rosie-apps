//! What is known about a game: who made it, when, what kind of game it is, and for how
//! many players, from the libretro database (github.com/libretro/libretro-database).
//!
//! The database has a list for each of these, for each console. A game is found in them
//! by the checksum (CRC-32) of its file, so a renamed file is still found. The lists are
//! fetched once and kept, and fetched again a month later.

use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};

use crate::art::{self, Get, NetError};
use crate::shelf::{write_atomic, Game};

const RAW: &str = "https://raw.githubusercontent.com/libretro/libretro-database/master/metadat";
/// A list is fetched again after this long (s).
const LIST_FOR_S: u64 = 30 * 24 * 3600;
const MAX_LIST: usize = 8 << 20;
/// A game file is read for its checksum only up to this size.
const MAX_GAME: u64 = 64 << 20;

const GB: &str = "Nintendo - Game Boy";
const GBC: &str = "Nintendo - Game Boy Color";
const GBA: &str = "Nintendo - Game Boy Advance";

/// The lists asked for, and the word their value is under.
const FIELDS: [(&str, &str); 5] = [
    ("developer", "developer"),
    ("publisher", "publisher"),
    ("releaseyear", "releaseyear"),
    ("genre", "genre"),
    ("maxusers", "users"),
];

/// What the database says about a game; empty where it says nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    /// Its full name there ("Pokemon - Emerald Version (USA, Europe)").
    pub name: String,
    pub developer: String,
    pub publisher: String,
    pub year: String,
    pub genre: String,
    pub players: String,
}

impl Details {
    /// The places it was sold in, from the brackets of its name ("USA, Europe").
    pub fn region(&self) -> String {
        let Some(open) = self.name.find('(') else {
            return String::new();
        };
        let rest = &self.name[open + 1..];
        rest.find(')')
            .map_or(String::new(), |e| rest[..e].to_string())
    }
}

/// What came of looking a game up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Found(Details),
    /// The lists were had, and the game is not in them.
    NotFound,
    /// A list could not be had.
    Offline,
}

/// What is known about a game without the net: from its file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFacts {
    pub file: String,
    pub bytes: u64,
    pub crc: u32,
    /// The title in its header.
    pub title: String,
    /// The game's code in its header (an Advance's "BPEE").
    pub code: String,
}

/// What a look-up sends: the file's facts at once, then what came of the database.
pub type News = (Option<FileFacts>, Option<Lookup>);

/// The CRC-32 (as zip has it) of some bytes.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for b in bytes {
        crc ^= *b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// The facts in a game's file.
pub fn file_facts(path: &Path) -> Option<FileFacts> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_GAME)
        .read_to_end(&mut bytes)
        .ok()?;
    let ascii = |r: std::ops::Range<usize>| -> String {
        bytes
            .get(r)
            .unwrap_or(&[])
            .iter()
            .take_while(|b| **b != 0)
            .filter(|b| b.is_ascii_graphic() || **b == b' ')
            .map(|b| *b as char)
            .collect::<String>()
            .trim()
            .to_string()
    };
    let advance = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gba"));
    let (title, code) = if advance {
        (ascii(0xA0..0xAC), ascii(0xAC..0xB0))
    } else {
        // A Game Boy's title is 16 letters, or 11 and a code of 4 on later games.
        (ascii(0x134..0x144), String::new())
    };
    Some(FileFacts {
        file: path.file_name()?.to_string_lossy().to_string(),
        bytes: bytes.len() as u64,
        crc: crc32(&bytes),
        title,
        code,
    })
}

/// Where to look a game up, the likeliest first.
fn systems(game: &Game) -> &'static [&'static str] {
    match (game.advance, game.color) {
        (true, _) => &[GBA],
        (_, true) => &[GBC, GB],
        _ => &[GB, GBC],
    }
}

/// The game's entry in a list: its name, and the value under `word`.
pub fn entry(list: &str, crc: u32, word: &str) -> Option<(String, String)> {
    let mark = format!("crc {crc:08X}");
    let mut from = 0;
    while let Some(at) = list[from..].find(&mark) {
        let at = from + at;
        from = at + mark.len();
        // Only a whole checksum ("crc 1F1C08FB )", not the start of a longer word).
        if list[from..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        let start = list[..at].rfind("game (").unwrap_or(0);
        let block = &list[start..at];
        let value = |key: &str| -> Option<String> {
            block.lines().find_map(|line| {
                let rest = line.trim().strip_prefix(key)?.strip_prefix(' ')?.trim();
                Some(rest.trim_matches('"').to_string())
            })
        };
        if let Some(v) = value(word) {
            return Some((
                value("comment")
                    .or_else(|| value("name"))
                    .unwrap_or_default(),
                v,
            ));
        }
    }
    None
}

/// A list, kept or fetched (and kept).
fn list(dir: &Path, system: &str, field: &str, now: u64, get: Get) -> Option<String> {
    let path = dir.join(system).join(format!("{field}.dat"));
    let kept = std::fs::read_to_string(&path).ok();
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .is_some_and(|t| now < t.as_secs() + LIST_FOR_S);
    if let (Some(k), true) = (&kept, fresh) {
        return Some(k.clone());
    }
    let url = format!("{RAW}/{field}/{}.dat", system.replace(' ', "%20"));
    match get(&url, MAX_LIST) {
        Ok(bytes) => {
            write_atomic(&path, &bytes);
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        // An old list is better than none.
        Err(_) => kept,
    }
}

/// A game looked up by its checksum. See the module text.
pub fn look_up(dir: &Path, game: &Game, crc: u32, now: u64, get: Get) -> Lookup {
    let mut offline = false;
    for system in systems(game) {
        let mut d = Details::default();
        let mut any = false;
        for (field, word) in FIELDS {
            let Some(text) = list(dir, system, field, now, get) else {
                offline = true;
                continue;
            };
            if let Some((name, v)) = entry(&text, crc, word) {
                any = true;
                if d.name.is_empty() {
                    d.name = name;
                }
                match field {
                    "developer" => d.developer = v,
                    "publisher" => d.publisher = v,
                    "releaseyear" => d.year = v,
                    "genre" => d.genre = v,
                    _ => d.players = v,
                }
            }
        }
        if any {
            return Lookup::Found(d);
        }
    }
    if offline {
        Lookup::Offline
    } else {
        Lookup::NotFound
    }
}

/// A game's facts at once, then what the database says, on a thread of their own.
/// Only what was kept when `net` is off.
pub fn fetch(game: Game, data: &Path, net: bool) -> Receiver<News> {
    let dir = data.join("meta");
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new()
        .name("inkboy-meta".into())
        .spawn(move || {
            let Some(facts) = game.path.as_deref().and_then(file_facts) else {
                let _ = tx.send((None, Some(Lookup::NotFound)));
                return;
            };
            let crc = facts.crc;
            if tx.send((Some(facts), None)).is_err() {
                return;
            }
            let agent = art::agent();
            let online = |url: &str, max: usize| art::fetch(&agent, url, max);
            let offline = |_: &str, _: usize| Err(NetError::Offline);
            let get: Get = if net { &online } else { &offline };
            let _ = tx.send((None, Some(look_up(&dir, &game, crc, art::now_s(), get))));
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "clrmamepro (\n\tname \"Nintendo - Game Boy Advance\"\n)\n\ngame (\n\tcomment \"Pokemon - Emerald Version (USA, Europe)\"\n\tdeveloper \"Game Freak\"\n\trom ( crc 1F1C08FB )\n)\n\ngame (\n\tcomment \"Other (Japan)\"\n\tdeveloper \"Someone\"\n\trom ( crc 1F1C08FBAA )\n)\n";
    const USERS: &str = "game (\n\tcomment \"Pokemon - Emerald Version (USA, Europe)\"\n\tusers 5\n\trom ( crc 1F1C08FB )\n)\n";

    #[test]
    fn crc_is_the_zip_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_game_is_found_by_its_checksum() {
        assert_eq!(
            entry(DEV, 0x1F1C08FB, "developer"),
            Some((
                "Pokemon - Emerald Version (USA, Europe)".into(),
                "Game Freak".into()
            ))
        );
        assert_eq!(
            entry(USERS, 0x1F1C08FB, "users").map(|e| e.1),
            Some("5".into())
        );
        assert_eq!(entry(DEV, 0x12345678, "developer"), None);
    }

    #[test]
    fn lists_are_fetched_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("inkboy-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let game = Game {
            path: None,
            name: "Emerald".into(),
            key: "e".into(),
            color: false,
            advance: true,
        };
        let asked = std::cell::Cell::new(0);
        let get = |url: &str, _: usize| -> Result<Vec<u8>, NetError> {
            asked.set(asked.get() + 1);
            assert!(
                url.contains("Nintendo%20-%20Game%20Boy%20Advance.dat"),
                "{url}"
            );
            Ok(if url.contains("/maxusers/") {
                USERS
            } else {
                DEV
            }
            .as_bytes()
            .to_vec())
        };
        let found = look_up(&dir, &game, 0x1F1C08FB, art::CLOCK_SET_AFTER + 10, &get);
        let Lookup::Found(d) = found else {
            panic!("{found:?}")
        };
        assert_eq!(d.developer, "Game Freak");
        assert_eq!(d.players, "5");
        assert_eq!(d.year, "");
        assert_eq!(d.region(), "USA, Europe");
        assert_eq!(asked.get(), 5);
        // Kept: not fetched again.
        let none = |_: &str, _: usize| -> Result<Vec<u8>, NetError> { Err(NetError::Offline) };
        assert!(matches!(
            look_up(&dir, &game, 0x1F1C08FB, art::now_s(), &none),
            Lookup::Found(_)
        ));
        assert_eq!(
            look_up(&dir, &game, 0x0BAD0BAD, art::now_s(), &none),
            Lookup::NotFound
        );
        let _ = std::fs::remove_dir_all(&dir);
        let gone = look_up(&dir, &game, 0x1F1C08FB, art::now_s(), &none);
        assert_eq!(gone, Lookup::Offline);
    }
}
