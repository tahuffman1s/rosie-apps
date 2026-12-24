//! Cheats, from the libretro database's lists of them (github.com/libretro/libretro-database,
//! `cht/`): nothing to type, each has a name and is switched on or off.
//!
//! A game's list is found by the words of its file's name (then of the title in its header)
//! among the names of the lists, fetched from GitHub once a month, and kept once fetched. Only
//! cheats Inkboy can do are offered:
//!
//! - Game Boy and Game Boy Color: GameShark codes (`01VVLLHH`: a byte of memory kept at a
//!   value, `9x` for a bank of the colour console's work memory) and Game Genie codes
//!   (`ABC-DEF-GHI`: a byte of the game's program changed, where it was a given byte).
//! - Game Boy Advance: CodeBreaker codes, not encrypted (`3AAAAAAA 00VV`, `8AAAAAAA VVVV`,
//!   and their conditions, fills, ORs, ANDs and adds).
//!
//! The codes that change memory do so after every picture of the game; the Game Genie's
//! change the program once, and are undone when switched off.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use crate::art::{self, Get, NetError};
use crate::machine::{button, Machine};
use crate::shelf::{write_atomic, Game};

const API: &str = "https://api.github.com/repos/libretro/libretro-database/git/trees";
const RAW: &str = "https://raw.githubusercontent.com/libretro/libretro-database/master/cht";
/// A list of names is fetched again after this long (s).
const LIST_FOR_S: u64 = 30 * 24 * 3600;
/// A game without cheats is asked about again after this long (s).
const NONE_FOR_S: u64 = 7 * 24 * 3600;
const MAX_LIST: usize = 16 << 20;
const MAX_FILE: usize = 4 << 20;

const GB: &str = "Nintendo - Game Boy";
const GBC: &str = "Nintendo - Game Boy Color";
const GBA: &str = "Nintendo - Game Boy Advance";

/// One step of a cheat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// A byte of memory kept at a value (in a bank of work memory, if given).
    Poke {
        addr: u32,
        bank: Option<u8>,
        v: u8,
    },
    /// A byte of the program changed (where it was `compare`).
    Patch {
        addr: u16,
        v: u8,
        compare: Option<u8>,
    },
    /// 1 or 2 bytes of memory kept at a value.
    Write {
        addr: u32,
        bytes: u8,
        v: u16,
    },
    Or {
        addr: u32,
        v: u16,
    },
    And {
        addr: u32,
        v: u16,
    },
    Add {
        addr: u32,
        v: u16,
    },
    /// `count` halfwords, `step` bytes apart, from `v` up by `inc` each.
    Fill {
        addr: u32,
        v: u16,
        inc: u16,
        count: u16,
        step: u16,
    },
    /// The next step only if the halfword there passes the test.
    If {
        addr: u32,
        v: u16,
        test: Test,
    },
    /// The next step only while these buttons (the Advance's bits) are held.
    IfKeys {
        mask: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Test {
    Equal,
    NotEqual,
    /// Any of `v`'s bits set.
    Any,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cheat {
    pub name: String,
    pub ops: Vec<Op>,
}

/// What came of looking for a game's cheats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    List(Vec<Cheat>),
    /// The database has none for it (or none Inkboy can do).
    None,
    /// The lists could not be had.
    Offline,
}

/// The cheats switched on, as the game runs them.
#[derive(Default)]
pub struct Active {
    ops: Vec<Op>,
    /// What the Game Genie's changes changed, to put back.
    undo: Vec<(usize, u8)>,
}

impl Active {
    /// The cheats in `on` switched on in `m` (after those before are undone).
    pub fn switch(&mut self, m: &mut dyn Machine, on: &[&Cheat]) {
        m.unpatch(&self.undo);
        self.undo.clear();
        self.ops.clear();
        for c in on {
            for op in &c.ops {
                match *op {
                    Op::Patch { addr, v, compare } => self.undo.extend(m.patch(addr, v, compare)),
                    op => self.ops.push(op),
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Memory set as the cheats say, after a picture; `held`: the buttons held
    /// ([`button`] bits).
    pub fn apply(&self, m: &mut dyn Machine, held: u16) {
        let keys = advance_keys(held);
        let mut skip = false;
        for op in &self.ops {
            if std::mem::take(&mut skip) {
                continue;
            }
            match *op {
                Op::Poke {
                    addr,
                    bank: None,
                    v,
                } => m.mem_write(addr, 1, v as u32),
                Op::Poke {
                    addr,
                    bank: Some(b),
                    v,
                } => m.mem_write_bank(addr, b, v),
                Op::Patch { .. } => {}
                Op::Write { addr, bytes, v } => m.mem_write(addr, bytes, v as u32),
                Op::Or { addr, v } => {
                    let was = m.mem_read(addr, 2);
                    m.mem_write(addr, 2, was | v as u32);
                }
                Op::And { addr, v } => {
                    let was = m.mem_read(addr, 2);
                    m.mem_write(addr, 2, was & v as u32);
                }
                Op::Add { addr, v } => {
                    let was = m.mem_read(addr, 2) as u16;
                    m.mem_write(addr, 2, was.wrapping_add(v) as u32);
                }
                Op::Fill {
                    addr,
                    v,
                    inc,
                    count,
                    step,
                } => {
                    let (mut a, mut v) = (addr, v);
                    for _ in 0..count {
                        m.mem_write(a, 2, v as u32);
                        a = a.wrapping_add(step as u32);
                        v = v.wrapping_add(inc);
                    }
                }
                Op::If { addr, v, test } => {
                    let now = m.mem_read(addr, 2) as u16;
                    skip = !match test {
                        Test::Equal => now == v,
                        Test::NotEqual => now != v,
                        Test::Any => now & v != 0,
                    };
                }
                Op::IfKeys { mask } => skip = keys & mask != mask,
            }
        }
    }
}

/// The buttons in the order of the Advance's register.
fn advance_keys(held: u16) -> u16 {
    [
        (button::A, 0x001),
        (button::B, 0x002),
        (button::SELECT, 0x004),
        (button::START, 0x008),
        (button::RIGHT, 0x010),
        (button::LEFT, 0x020),
        (button::UP, 0x040),
        (button::DOWN, 0x080),
        (button::R, 0x100),
        (button::L, 0x200),
    ]
    .iter()
    .filter(|(b, _)| held & b != 0)
    .fold(0, |k, (_, bit)| k | bit)
}

fn hex(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 8 {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

/// A Game Boy code: GameShark or Game Genie. `None` for what Inkboy cannot do.
fn gb_op(code: &str) -> Option<Op> {
    let plain: String = code.chars().filter(|c| *c != '-').collect();
    if !plain.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d = |i: usize| u8::from_str_radix(&plain[i..=i], 16).ok();
    match (plain.len(), code.contains('-')) {
        (8, false) => {
            let w = hex(&plain)?;
            let (t, v) = ((w >> 24) as u8, (w >> 16) as u8);
            let addr = (w & 0xFF) << 8 | (w >> 8 & 0xFF);
            // Only memory: a write lower down would switch the cartridge's banks.
            if addr < 0x8000 {
                return None;
            }
            let bank = match t {
                0x00 | 0x01 | 0x10 | 0x11 | 0x80..=0x87 => None,
                0x90..=0x97 => Some(t & 7),
                _ => return None,
            };
            Some(Op::Poke { addr, bank, v })
        }
        (6 | 9, true) => {
            let v = d(0)? << 4 | d(1)?;
            let addr = ((d(5)? ^ 0xF) as u16) << 12
                | (d(2)? as u16) << 8
                | (d(3)? as u16) << 4
                | d(4)? as u16;
            if addr >= 0x8000 {
                return None;
            }
            let compare = if plain.len() == 9 {
                Some((d(6)? << 4 | d(8)?).rotate_right(2) ^ 0xBA)
            } else {
                None
            };
            Some(Op::Patch { addr, v, compare })
        }
        _ => None,
    }
}

/// An Advance cheat's CodeBreaker lines (`AAAAAAAA VVVV`). `None` if any is one Inkboy
/// cannot do; master codes and hooks are left out.
fn cb_ops(parts: &[&str]) -> Option<Vec<Op>> {
    // Lines written in one piece ("320375D40000") are split.
    let mut words = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let p = parts[i];
        match p.len() {
            12 => {
                words.push((hex(&p[..8])?, hex(&p[8..])?));
                i += 1;
            }
            8 if parts.get(i + 1).is_some_and(|v| v.len() == 4) => {
                words.push((hex(p)?, hex(parts[i + 1])?));
                i += 2;
            }
            _ => return None,
        }
    }
    let mut ops = Vec::new();
    let mut it = words.into_iter();
    while let Some((w, v)) = it.next() {
        let addr = w & 0x0FFF_FFFF;
        let v16 = v as u16;
        ops.push(match w >> 28 {
            0 | 1 => continue,
            2 => Op::Or { addr, v: v16 },
            3 => Op::Write {
                addr,
                bytes: 1,
                v: v16 & 0xFF,
            },
            4 => {
                let (n, step) = it.next()?;
                Op::Fill {
                    addr,
                    v: v16,
                    inc: (n >> 16) as u16,
                    count: n as u16,
                    step: step as u16,
                }
            }
            6 => Op::And { addr, v: v16 },
            7 => Op::If {
                addr,
                v: v16,
                test: Test::Equal,
            },
            8 => Op::Write {
                addr,
                bytes: 2,
                v: v16,
            },
            0xA => Op::If {
                addr,
                v: v16,
                test: Test::NotEqual,
            },
            0xD => Op::IfKeys { mask: v16 & 0x3FF },
            0xE => Op::Add { addr, v: v16 },
            0xF => Op::If {
                addr,
                v: v16,
                test: Test::Any,
            },
            _ => return None,
        });
    }
    // A condition needs a step after it.
    if matches!(ops.last(), Some(Op::If { .. } | Op::IfKeys { .. })) {
        return None;
    }
    Some(ops)
}

/// A name with its HTML marks made letters ("Pok&eacute;mon" is "Pokémon", near enough).
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = after.find(';').filter(|e| *e <= 8) else {
            out.push('&');
            rest = after;
            continue;
        };
        let name = &after[..end];
        let ch = match name {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "nbsp" => Some(' '),
            _ if name.starts_with('#') => name[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => {
                // é, è, ü, ô and the rest: the plain letter.
                let marks = [
                    "acute", "grave", "uml", "circ", "tilde", "ring", "cedil", "slash",
                ];
                marks
                    .iter()
                    .find_map(|m| name.strip_suffix(m))
                    .filter(|l| l.len() == 1)
                    .and_then(|l| l.chars().next())
            }
        };
        match ch {
            Some(c) => out.push(c),
            None => {
                out.push('&');
                out.push_str(name);
                out.push(';');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The cheats of a list (libretro's `.cht`) that Inkboy can do.
pub fn parse(text: &str, advance: bool) -> Vec<Cheat> {
    let mut names = std::collections::BTreeMap::<u32, String>::new();
    let mut codes = std::collections::BTreeMap::<u32, String>::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"').to_string();
        let Some(rest) = key.strip_prefix("cheat") else {
            continue;
        };
        let Some((n, field)) = rest.split_once('_') else {
            continue;
        };
        let Ok(n) = n.parse::<u32>() else { continue };
        match field {
            "desc" => names.insert(n, value),
            "code" => codes.insert(n, value),
            _ => None,
        };
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (n, code) in codes {
        let name = unescape(names.get(&n).map_or("", |s| s.as_str()))
            .trim()
            .to_string();
        let parts: Vec<&str> = code
            .split(['+', ' ', ','])
            .filter(|p| !p.is_empty())
            .collect();
        if name.is_empty() || parts.is_empty() {
            continue;
        }
        let ops = if advance {
            cb_ops(&parts)
        } else {
            parts.iter().map(|p| gb_op(p)).collect::<Option<Vec<Op>>>()
        };
        let Some(ops) = ops.filter(|o| !o.is_empty()) else {
            continue;
        };
        // A name twice is one cheat (the first).
        if seen.insert(name.to_lowercase()) {
            out.push(Cheat { name, ops });
        }
    }
    out
}

/// Where to look for a game's cheats, the likeliest first.
fn systems(game: &Game) -> &'static [&'static str] {
    match (game.advance, game.color) {
        (true, _) => &[GBA],
        (_, true) => &[GBC, GB],
        _ => &[GB, GBC],
    }
}

/// The game's own list, as kept.
fn kept_file(data: &Path, key: &str) -> PathBuf {
    data.join("cheats").join(format!("{key}.cht"))
}

/// The cheats kept for a game from before, at once (no net).
pub fn kept(data: &Path, game: &Game) -> Option<Vec<Cheat>> {
    let text = std::fs::read_to_string(kept_file(data, &game.key)).ok()?;
    Some(parse(&text, game.advance))
}

/// The names of the lists of a console (without `.cht`): kept, or fetched from GitHub's
/// listing of the folder. `None` when they could not be had.
fn names(dir: &Path, system: &str, now: u64, get: Get) -> Option<Vec<String>> {
    let file = dir.join(format!("{system}.txt"));
    if let Ok(text) = std::fs::read_to_string(&file) {
        let mut lines = text.lines();
        let at = lines
            .next()
            .and_then(|l| l.parse::<u64>().ok())
            .unwrap_or(0);
        if now.saturating_sub(at) < LIST_FOR_S {
            return Some(lines.map(str::to_string).collect());
        }
    }
    let tree = |url: &str| -> Result<serde_json::Value, NetError> {
        let bytes = get(url, MAX_LIST)?;
        serde_json::from_slice(&bytes).map_err(|_| NetError::Offline)
    };
    let sha_of = |t: &serde_json::Value, name: &str| -> Option<String> {
        t["tree"]
            .as_array()?
            .iter()
            .find(|e| e["path"] == name)
            .and_then(|e| e["sha"].as_str())
            .map(str::to_string)
    };
    let found = (|| {
        let top = tree(&format!("{API}/master"))?;
        let Some(cht) = sha_of(&top, "cht") else {
            return Ok(Vec::new());
        };
        let lists = tree(&format!("{API}/{cht}"))?;
        let Some(sys) = sha_of(&lists, system) else {
            return Ok(Vec::new());
        };
        let folder = tree(&format!("{API}/{sys}"))?;
        Ok(folder["tree"]
            .as_array()
            .map(|t| {
                t.iter()
                    .filter_map(|e| e["path"].as_str()?.strip_suffix(".cht"))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default())
    })();
    match found {
        Ok(list) => {
            let mut text = now.to_string();
            for n in &list {
                text.push('\n');
                text.push_str(n);
            }
            write_atomic(&file, text.as_bytes());
            Some(list)
        }
        Err(NetError::NotThere) => Some(Vec::new()),
        Err(NetError::Offline) => None,
    }
}

/// A game's cheats: kept, or found and fetched (and kept). See the module text.
pub fn find(data: &Path, game: &Game, title: &str, now: u64, get: Get) -> Found {
    if let Some(list) = kept(data, game) {
        return if list.is_empty() {
            Found::None
        } else {
            Found::List(list)
        };
    }
    let dir = data.join("cheats");
    let none = dir.join(format!("{}.none", game.key));
    let none_at = std::fs::read_to_string(&none)
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok());
    if none_at.is_some_and(|at| now.saturating_sub(at) < NONE_FOR_S) {
        return Found::None;
    }
    let stem = game
        .path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map_or(game.name.clone(), |s| s.to_string_lossy().into_owned());
    let mut offline = false;
    for system in systems(game) {
        let Some(list) = names(&dir, system, now, get) else {
            offline = true;
            continue;
        };
        let Some(name) = art::best(&list, &stem).or_else(|| art::best(&list, title)) else {
            continue;
        };
        let url = format!("{RAW}/{}/{}.cht", art::escape(system), art::escape(name));
        match get(&url, MAX_FILE) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let cheats = parse(&text, game.advance);
                if cheats.is_empty() {
                    continue;
                }
                write_atomic(&kept_file(data, &game.key), text.as_bytes());
                return Found::List(cheats);
            }
            Err(NetError::NotThere) => continue,
            Err(NetError::Offline) => offline = true,
        }
    }
    if offline {
        return Found::Offline;
    }
    write_atomic(&none, now.to_string().as_bytes());
    Found::None
}

/// A game's cheats, looked for on a thread of their own. Only what was kept when `net` is
/// off.
pub fn fetch(game: Game, data: &Path, net: bool) -> Receiver<Found> {
    let data = data.to_path_buf();
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new()
        .name("inkboy-cheats".into())
        .spawn(move || {
            let title = game
                .path
                .as_deref()
                .map(art::header_title)
                .unwrap_or_default();
            let agent = art::agent();
            let online = |url: &str, max: usize| art::fetch(&agent, url, max);
            let offline = |_: &str, _: usize| Err(NetError::Offline);
            let get: Get = if net { &online } else { &offline };
            let _ = tx.send(find(&data, &game, &title, art::now_s(), get));
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: &str = "cheats = 4\n\ncheat0_desc = \"Infinite Money\"\ncheat0_code = \"019947D3+019948D3\"\ncheat0_enable = false\n\ncheat1_desc = \"Seen All Pok&eacute;mon &amp; More\"\ncheat1_code = \"01FF0AD3\"\n\ncheat2_desc = \"Pick a value\"\ncheat2_code = \"01??0AD3\"\n\ncheat3_desc = \"Walk Through Walls\"\ncheat3_code = \"00A-17B-C49\"\n";

    #[test]
    fn game_boy_codes_are_read() {
        let c = parse(RED, false);
        assert_eq!(c.len(), 3, "{c:?}");
        assert_eq!(c[0].name, "Infinite Money");
        assert_eq!(
            c[0].ops[0],
            Op::Poke {
                addr: 0xD347,
                bank: None,
                v: 0x99
            }
        );
        assert_eq!(c[1].name, "Seen All Pokemon & More");
        // A Game Genie code: 00 at 4A17 where it was C8 (C4 and 9, turned and flipped).
        assert_eq!(
            c[2].ops[0],
            Op::Patch {
                addr: 0x4A17,
                v: 0x00,
                compare: Some(0xC8)
            }
        );
        assert_eq!(
            gb_op("91FF10D0"),
            Some(Op::Poke {
                addr: 0xD010,
                bank: Some(1),
                v: 0xFF
            })
        );
        // A write to the cartridge's switches is no cheat.
        assert_eq!(gb_op("01FF0020"), None);
        assert_eq!(
            gb_op("3E8-01F"),
            Some(Op::Patch {
                addr: 0x0801,
                v: 0x3E,
                compare: None
            })
        );
    }

    #[test]
    fn codebreaker_codes_are_read() {
        let text = "cheat0_desc = \"Master Code\"\ncheat0_code = \"0000187B+000A+1003DBE4+0007\"\n\
                    cheat1_desc = \"No Random Battle\"\ncheat1_code = \"320375D4+0000\"\n\
                    cheat2_desc = \"Unlock All\"\ncheat2_code = \"43002130+FFFF+00000006+0002\"\n\
                    cheat3_desc = \"Select For Money\"\ncheat3_code = \"D0000020+0004+8201ABAC+0063\"\n\
                    cheat4_desc = \"Encrypted\"\ncheat4_code = \"9A5D3D2E+0D3B\"\n\
                    cheat5_desc = \"One Piece\"\ncheat5_code = \"8300247EFCA0\"\n\
                    cheat6_desc = \"GameShark\"\ncheat6_code = \"D8BAE4D9+4864DCE5\"\n";
        let c = parse(text, true);
        let names: Vec<&str> = c.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "No Random Battle",
                "Unlock All",
                "Select For Money",
                "One Piece"
            ]
        );
        assert_eq!(
            c[0].ops,
            [Op::Write {
                addr: 0x20375D4,
                bytes: 1,
                v: 0
            }]
        );
        assert_eq!(
            c[1].ops,
            [Op::Fill {
                addr: 0x3002130,
                v: 0xFFFF,
                inc: 0,
                count: 6,
                step: 2
            }]
        );
        assert_eq!(c[2].ops[0], Op::IfKeys { mask: 4 });
        assert_eq!(
            c[3].ops,
            [Op::Write {
                addr: 0x300247E,
                bytes: 2,
                v: 0xFCA0
            }]
        );
    }

    /// A console of memory only.
    struct Ram(Vec<u8>, Vec<u8>);
    impl Machine for Ram {
        fn size(&self) -> (usize, usize) {
            (1, 1)
        }
        fn frame_us(&self) -> u64 {
            1
        }
        fn is_color(&self) -> bool {
            false
        }
        fn title(&self) -> String {
            String::new()
        }
        fn set_buttons(&mut self, _: u16) {}
        fn set_clock(&mut self, _: i64) {}
        fn run_frame(&mut self, _: bool) {}
        fn grey(&self, _: &mut [u8]) {}
        fn changed_save(&mut self) -> Option<Vec<u8>> {
            None
        }
        fn save_state(&mut self) -> Vec<u8> {
            Vec::new()
        }
        fn load_state(&mut self, _: &[u8]) -> Result<(), String> {
            Ok(())
        }
        fn ra_peek(&self, addr: u32) -> u8 {
            self.0[addr as usize & 0xFFFF]
        }
        fn rgb(&self) -> Vec<u8> {
            Vec::new()
        }
        fn mem_read(&mut self, addr: u32, bytes: u8) -> u32 {
            (0..bytes as u32).fold(0, |v, i| {
                v | (self.0[(addr + i) as usize & 0xFFFF] as u32) << (8 * i)
            })
        }
        fn mem_write(&mut self, addr: u32, bytes: u8, v: u32) {
            for i in 0..bytes as u32 {
                self.0[(addr + i) as usize & 0xFFFF] = (v >> (8 * i)) as u8;
            }
        }
        fn patch(&mut self, addr: u16, v: u8, compare: Option<u8>) -> Vec<(usize, u8)> {
            let at = addr as usize;
            if compare.is_some_and(|c| self.1[at] != c) {
                return Vec::new();
            }
            let was = vec![(at, self.1[at])];
            self.1[at] = v;
            was
        }
        fn unpatch(&mut self, was: &[(usize, u8)]) {
            for (at, v) in was {
                self.1[*at] = *v;
            }
        }
    }

    #[test]
    fn cheats_change_memory_and_the_program_and_go_back() {
        let mut m = Ram(vec![0; 0x10000], vec![0xC8; 0x8000]);
        let money = Cheat {
            name: "m".into(),
            ops: vec![Op::Poke {
                addr: 0xD347,
                bank: None,
                v: 0x99,
            }],
        };
        let walls = Cheat {
            name: "w".into(),
            ops: vec![Op::Patch {
                addr: 0x4A17,
                v: 0,
                compare: Some(0xC8),
            }],
        };
        let held = Cheat {
            name: "h".into(),
            ops: vec![
                Op::IfKeys { mask: 4 },
                Op::Write {
                    addr: 0x100,
                    bytes: 2,
                    v: 0x1234,
                },
            ],
        };
        let mut a = Active::default();
        a.switch(&mut m, &[&money, &walls, &held]);
        assert_eq!(m.1[0x4A17], 0);
        a.apply(&mut m, 0);
        assert_eq!((m.0[0xD347], m.mem_read(0x100, 2)), (0x99, 0));
        a.apply(&mut m, button::SELECT);
        assert_eq!(m.mem_read(0x100, 2), 0x1234);
        a.switch(&mut m, &[]);
        assert_eq!(m.1[0x4A17], 0xC8);
        assert!(a.is_empty());
    }

    #[test]
    fn a_list_is_found_by_the_file_name_and_kept() {
        let data = std::env::temp_dir().join(format!("inkboy-cheats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let game = Game {
            path: Some(PathBuf::from(
                "/books/Pokemon - Red Version (USA, Europe).gb",
            )),
            name: "Pokemon Red".into(),
            key: "red".into(),
            color: false,
            advance: false,
        };
        let get = |url: &str, _: usize| -> Result<Vec<u8>, NetError> {
            let tree = |items: &[(&str, &str)]| {
                let t: Vec<_> = items
                    .iter()
                    .map(|(p, s)| serde_json::json!({"path": p, "sha": s}))
                    .collect();
                Ok(serde_json::to_vec(&serde_json::json!({ "tree": t })).unwrap())
            };
            match url {
                u if u.ends_with("/trees/master") => tree(&[("cht", "c1"), ("dat", "d1")]),
                u if u.ends_with("/trees/c1") => tree(&[(GB, "g1"), (GBC, "g2")]),
                u if u.ends_with("/trees/g1") => tree(&[
                    (
                        "Pokemon - Blue Version (USA, Europe) (SGB Enhanced).cht",
                        "x",
                    ),
                    (
                        "Pokemon - Red Version (USA, Europe) (SGB Enhanced).cht",
                        "y",
                    ),
                ]),
                u if u.contains("/cht/Nintendo%20-%20Game%20Boy/Pokemon%20-%20Red%20Version") => {
                    Ok(RED.as_bytes().to_vec())
                }
                u => panic!("{u}"),
            }
        };
        let Found::List(c) = find(&data, &game, "", art::CLOCK_SET_AFTER + 1, &get) else {
            panic!()
        };
        assert_eq!(c.len(), 3);
        // Kept: no net needed again.
        let none = |_: &str, _: usize| -> Result<Vec<u8>, NetError> { Err(NetError::Offline) };
        assert!(matches!(
            find(&data, &game, "", art::now_s(), &none),
            Found::List(_)
        ));
        let other = Game {
            key: "other".into(),
            ..game
        };
        assert_eq!(find(&data, &other, "", art::now_s(), &none), Found::Offline);
        let _ = std::fs::remove_dir_all(&data);
    }
}

#[cfg(test)]
mod corpus {
    /// How much of the database Inkboy can do (with INKBOY_CHT=<its cht folder>).
    #[test]
    fn the_database_is_mostly_read() {
        let Ok(root) = std::env::var("INKBOY_CHT") else {
            return;
        };
        for (system, advance) in [(super::GB, false), (super::GBC, false), (super::GBA, true)] {
            let (mut files, mut with, mut cheats, mut all) = (0, 0, 0, 0);
            for e in std::fs::read_dir(std::path::Path::new(&root).join(system)).unwrap() {
                let text = String::from_utf8_lossy(&std::fs::read(e.unwrap().path()).unwrap())
                    .into_owned();
                files += 1;
                all += text.matches("_code").count();
                let n = super::parse(&text, advance).len();
                cheats += n;
                with += (n > 0) as usize;
            }
            eprintln!("{system}: {with}/{files} games, {cheats}/{all} cheats");
        }
    }
}
