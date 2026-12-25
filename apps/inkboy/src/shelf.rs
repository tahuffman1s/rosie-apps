//! The games on the reader and what is kept for each: the game's own save, the moment it
//! was left at, three save slots, a picture of each, and how long it has been played.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::header_ok;
use crate::pad::Look;

/// Name of the built-in practice room in the save folder.
pub const PRACTICE_KEY: &str = "practice-room";
pub const SLOTS: usize = 3;
/// Folders below the books folder that are looked into.
const DEPTH: usize = 5;
const MOST: usize = 400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    /// The game file; `None` for the practice room that comes with the app.
    pub path: Option<PathBuf>,
    pub name: String,
    /// Folder name of its saves.
    pub key: String,
    pub color: bool,
    /// A Game Boy Advance game.
    pub advance: bool,
}

impl Game {
    pub fn practice() -> Game {
        Game {
            path: None,
            name: "Practice room".into(),
            key: PRACTICE_KEY.into(),
            color: false,
            advance: false,
        }
    }

    pub fn kind(&self) -> &'static str {
        match (&self.path, self.look()) {
            (None, _) => "Comes with Inkboy",
            (_, Look::Advance) => "Game Boy Advance",
            (_, Look::Color) => "Game Boy Color",
            (_, Look::GameBoy) => "Game Boy",
        }
    }

    /// Which console it plays on.
    pub fn look(&self) -> Look {
        if self.advance {
            Look::Advance
        } else if self.color {
            Look::Color
        } else {
            Look::GameBoy
        }
    }
}

/// A file name as a title: no extension, no "(USA)" or "[!]" tags, spaces for underscores.
pub fn clean_name(stem: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for ch in stem.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            '_' if depth == 0 => out.push(' '),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let name = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        stem.trim().to_string()
    } else {
        name
    }
}

fn key_of(file: &str) -> String {
    // The file name, less what a folder name may not hold on the reader's storage.
    file.chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

pub(crate) fn game_at(path: &Path) -> Option<Game> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "gb" && ext != "gbc" && ext != "gba" {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    if stem.starts_with('.') {
        return None;
    }
    // The header says whether it is a colour game; a file without one is still listed, and
    // says what is wrong when it is opened.
    if ext == "gba" {
        return Some(Game {
            path: Some(path.to_path_buf()),
            name: clean_name(stem),
            key: key_of(&format!("{stem}.{ext}")),
            color: false,
            advance: true,
        });
    }
    let mut head = [0u8; 0x150];
    let color = {
        use std::io::Read;
        let ok = std::fs::File::open(path)
            .and_then(|mut f| f.read_exact(&mut head))
            .is_ok();
        if ok && header_ok(&head) {
            head[0x143] & 0x80 != 0
        } else {
            ext == "gbc"
        }
    };
    Some(Game {
        path: Some(path.to_path_buf()),
        name: clean_name(stem),
        key: key_of(&format!("{stem}.{ext}")),
        color,
        advance: false,
    })
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Game>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        if out.len() >= MOST {
            return;
        }
        let path = e.path();
        let hidden = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_none_or(|n| n.starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            if depth < DEPTH {
                walk(&path, depth + 1, out);
            }
        } else if let Some(g) = game_at(&path) {
            out.push(g);
        }
    }
}

/// Every game file under `books`, by name. The same file name in two folders is one game.
pub fn scan(books: &Path) -> Vec<Game> {
    let mut out = Vec::new();
    walk(books, 0, &mut out);
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    out.dedup_by(|a, b| a.key == b.key);
    out
}

/// Write through a temporary file so a power cut leaves the old file whole. Errors are
/// ignored: a save that cannot be written must not stop the game.
pub fn write_atomic(path: &Path, bytes: &[u8]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

enum Job {
    Write(PathBuf, Vec<u8>),
    Flush(std::sync::mpsc::Sender<()>),
}

/// Writes files on a thread of its own, in the order they were given, so that a game that
/// is playing never waits for the storage. [`flush`](Self::flush) waits for what was given.
pub struct Writer {
    tx: Option<std::sync::mpsc::Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Default for Writer {
    fn default() -> Writer {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("inkboy-writer".into())
            .spawn(move || {
                for job in rx {
                    match job {
                        Job::Write(path, bytes) => write_atomic(&path, &bytes),
                        Job::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })
            .ok();
        Writer {
            tx: thread.is_some().then_some(tx),
            thread,
        }
    }
}

impl Writer {
    /// Write `bytes` to `path` soon (at once, if no thread could be started).
    pub fn write(&self, path: PathBuf, bytes: Vec<u8>) {
        match &self.tx {
            Some(tx) => {
                if let Err(e) = tx.send(Job::Write(path, bytes)) {
                    if let Job::Write(p, b) = e.0 {
                        write_atomic(&p, &b);
                    }
                }
            }
            None => write_atomic(&path, &bytes),
        }
    }

    /// Wait until everything given so far is written.
    pub fn flush(&self) {
        if let Some(tx) = &self.tx {
            let (done, wait) = std::sync::mpsc::channel();
            if tx.send(Job::Flush(done)).is_ok() {
                let _ = wait.recv();
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // The thread writes what is left, then ends.
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What is remembered about one game besides its saves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    /// When it was last played (seconds since 1970); 0 for never.
    pub last_played: i64,
    /// How long it has been played, in seconds.
    pub seconds: u64,
    /// When each slot was saved.
    pub slots: [Option<i64>; SLOTS],
    /// The slots that are locked: nothing is saved over them.
    pub locked: [bool; SLOTS],
}

/// The files of one game, in the app's own folder.
#[derive(Clone, Debug)]
pub struct Saves {
    dir: PathBuf,
}

impl Saves {
    pub fn new(data: &Path, key: &str) -> Saves {
        Saves {
            dir: data.join("saves").join(key),
        }
    }
    /// The game's own save (what the cartridge battery kept).
    pub fn battery(&self) -> PathBuf {
        self.dir.join("battery.sav")
    }
    /// The moment the game was left at.
    pub fn auto(&self) -> PathBuf {
        self.dir.join("auto.state")
    }
    pub fn auto_shot(&self) -> PathBuf {
        self.dir.join("auto.shot")
    }
    pub fn slot(&self, n: usize) -> PathBuf {
        self.dir.join(format!("slot{}.state", n + 1))
    }
    pub fn slot_shot(&self, n: usize) -> PathBuf {
        self.dir.join(format!("slot{}.shot", n + 1))
    }
    pub fn meta(&self) -> Meta {
        std::fs::read(self.dir.join("meta.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn set_meta(&self, m: &Meta) {
        write_atomic(
            &self.meta_file(),
            &serde_json::to_vec(m).unwrap_or_default(),
        );
    }
    pub fn meta_file(&self) -> PathBuf {
        self.dir.join("meta.json")
    }
    /// The names of the cheats switched on.
    pub fn cheats_on(&self) -> PathBuf {
        self.dir.join("cheats.json")
    }
}

/// A saved picture of the game screen: grey levels, of a size a machine has.
/// The order of the games on the shelf (favourites always first).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    /// By name.
    #[default]
    Name,
    /// The last played first.
    Recent,
    /// The most played first.
    Played,
    /// Game Boy, then Color, then Advance.
    Console,
}

impl Sort {
    pub fn next(self) -> Sort {
        match self {
            Sort::Name => Sort::Recent,
            Sort::Recent => Sort::Played,
            Sort::Played => Sort::Console,
            Sort::Console => Sort::Name,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => "A-Z",
            Sort::Recent => "RECENT",
            Sort::Played => "PLAYED",
            Sort::Console => "CONSOLE",
        }
    }
}

/// Games in the order asked for, favourites first; `meta` gives each one's play.
pub fn order(
    games: &mut [Game],
    sort: Sort,
    favourites: &std::collections::BTreeSet<String>,
    meta: impl Fn(&Game) -> Meta,
) {
    let console = |g: &Game| match g.look() {
        Look::GameBoy => 0,
        Look::Color => 1,
        Look::Advance => 2,
    };
    let mut keyed: Vec<(Game, Meta)> = games.iter().map(|g| (g.clone(), meta(g))).collect();
    keyed.sort_by(|(a, ma), (b, mb)| {
        let fav = favourites
            .contains(&b.key)
            .cmp(&favourites.contains(&a.key));
        let by = match sort {
            Sort::Name => std::cmp::Ordering::Equal,
            Sort::Recent => mb.last_played.cmp(&ma.last_played),
            Sort::Played => mb.seconds.cmp(&ma.seconds),
            Sort::Console => console(a).cmp(&console(b)),
        };
        fav.then(by)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.key.cmp(&b.key))
    });
    for (slot, (g, _)) in games.iter_mut().zip(keyed) {
        *slot = g;
    }
}

pub fn read_shot(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path)
        .ok()
        .filter(|b| crate::pad::View::known(b.len()))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// How many times real speed "fast forward" runs.
    pub speed: u32,
    /// The page keys press A (forward) and B (back).
    pub page_keys: bool,
    /// The game's art is fetched from the internet for the top of the game screen.
    pub art: bool,
    /// The game last played, for the "Continue" card.
    pub last: Option<String>,
    /// Game Boy Advance code is recompiled for the reader's processor (else interpreted:
    /// slower, to tell whether a fault is the recompiler's).
    pub recompile: bool,
    /// With the recompiler: each new block checked against the interpreter first (slower
    /// to start, and what differed is written to `recompiler.log`).
    pub recompile_check: bool,
    /// Game Boy Advance code recompiled less exactly to the console's clock, for speed
    /// (FAST; else ACCURATE).
    pub fast: bool,
    /// Only every other line of an Advance picture drawn, each the next one too.
    pub half_lines: bool,
    /// The Advance's memory with no wait states.
    pub no_waits: bool,
    /// How dark Game Boy Advance pictures are: a step of `machine::SHADES`.
    pub shade: u8,
    /// A held A, or B, presses again and again (turbo).
    pub turbo_a: bool,
    pub turbo_b: bool,
    /// How many greys Game Boy Advance pictures have: 8, or the Game Boy's 4.
    pub greys: u8,
    /// A Game Boy Advance picture at three panel dots a game dot, every dot alike (smaller),
    /// rather than as wide as the screen (its dots three or four).
    pub sharp: bool,
    /// How much of an Advance picture's light and dark goes to plain white and black: 0
    /// (soft) to 2 (strong).
    pub contrast: u8,
    /// The A button presses the game's B, and B its A.
    pub swap_ab: bool,
    /// The direction pad on the right and A and B on the left, for the left hand.
    pub lefty: bool,
    /// Fast forward is on only while its key is held, rather than switched by a tap.
    pub fast_hold: bool,
    /// The rewind key held goes back for as long as it is held, and the game plays on
    /// from there when it is let go (else a tap opens the rewind).
    pub rewind_hold: bool,
    /// Before `speed_view`: the speed shown, with where the time went.
    pub show_speed: bool,
    /// How fast the game runs, in a corner of its picture: 0 not at all, 1 as a percentage,
    /// 2 in pictures a second, 3 as a percentage with where the time went.
    pub speed_view: u8,
    /// The whole screen is driven clean this often while a game plays (minutes; 0: never).
    pub refresh_min: u32,
    /// A game left alone pauses itself after this long (minutes; 0: never).
    pub idle_min: u32,
    /// How far back the rewind goes (seconds; 0: no rewind is kept).
    pub rewind_s: u32,
    /// A round number of hours played is told in a box over the game.
    pub milestones: bool,
    /// The order of the shelf.
    pub sort: Sort,
    /// The games marked as favourites (by key): first on the shelf.
    pub favourites: std::collections::BTreeSet<String>,
    /// The picture is looked at 60 times a second and sent at once (QUICK), not 25 times
    /// with a tile again when the panel has shown it (STEADY).
    pub quick_looks: bool,
    /// Looked at 60 times a second, a tile at once where the dots it turns have arrived
    /// and held where they are on their way (BY SPEED).
    pub by_speed: bool,
    /// With `quick_looks`, every picture of the game where it has the time (QUICK 60).
    pub sixty: bool,
    /// How many pictures ahead of the game the one shown is, to make up for the time the
    /// panel takes: 0 (none) to 3.
    pub run_ahead: u8,
    /// The picture while it moves in the panel's quick mode of four greys, not in black
    /// and white dots.
    pub four_greys: bool,
    /// What moves goes in the display's direct mode where it has one (DIRECT DRIVE).
    pub direct: bool,
    /// Settings kept from before QUICK became the motion it comes with are taken to it
    /// once (0: not yet); what is chosen after that is kept.
    #[serde(default = "not_yet")]
    pub tuned: u8,
    /// The games with options of their own (by key), where they are unlike the ones above.
    pub games: std::collections::BTreeMap<String, Own>,
    /// The frame around a sharp picture: one of the options' FRAMES (0: none).
    pub frame: u8,
    /// The console's body: one of the options' SHELLS.
    pub shell: u8,
    /// The code was pressed on the shelf: every shell is the player's.
    pub secret: bool,
    /// The questions of the first start were asked (or it is not the first start: a
    /// settings file from before them has been greeted already).
    #[serde(default = "yes")]
    pub greeted: bool,
    /// The games (by key) the player was asked about once, when they ran slowly.
    pub asked: std::collections::BTreeSet<String>,
    /// The days a game was played on (days since 1970, by the reader's clock): the last
    /// two months of them.
    pub days: std::collections::BTreeSet<i64>,
    /// When the console was first switched on (seconds since 1970; 0: not known).
    pub since: i64,
}

fn yes() -> bool {
    true
}

/// The options a game can have its own of: changed while it is open, they are kept for it
/// alone; changed on the shelf, they are every other game's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub recompile: bool,
    pub recompile_check: bool,
    pub fast: bool,
    pub half_lines: bool,
    pub no_waits: bool,
    pub shade: u8,
    pub turbo_a: bool,
    pub turbo_b: bool,
    pub greys: u8,
    pub sharp: bool,
    pub contrast: u8,
    pub swap_ab: bool,
}

impl Default for Own {
    fn default() -> Own {
        Own::of(&Settings::default())
    }
}

impl Own {
    /// These options as `s` has them.
    pub fn of(s: &Settings) -> Own {
        Own {
            recompile: s.recompile,
            recompile_check: s.recompile_check,
            fast: s.fast,
            half_lines: s.half_lines,
            no_waits: s.no_waits,
            shade: s.shade,
            turbo_a: s.turbo_a,
            turbo_b: s.turbo_b,
            greys: s.greys,
            sharp: s.sharp,
            contrast: s.contrast,
            swap_ab: s.swap_ab,
        }
    }

    /// Put them into `s`.
    pub fn put(&self, s: &mut Settings) {
        s.recompile = self.recompile;
        s.recompile_check = self.recompile_check;
        s.fast = self.fast;
        s.half_lines = self.half_lines;
        s.no_waits = self.no_waits;
        s.shade = self.shade.min(crate::machine::SHADES - 1);
        s.turbo_a = self.turbo_a;
        s.turbo_b = self.turbo_b;
        s.greys = if self.greys == 4 { 4 } else { 8 };
        s.sharp = self.sharp;
        s.contrast = self.contrast.min(2);
        s.swap_ab = self.swap_ab;
    }
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            speed: 3,
            page_keys: true,
            art: true,
            last: None,
            recompile: true,
            recompile_check: false,
            fast: false,
            half_lines: false,
            no_waits: false,
            shade: crate::machine::DEFAULT_SHADE,
            turbo_a: false,
            turbo_b: false,
            greys: 8,
            sharp: false,
            contrast: 1,
            swap_ab: false,
            lefty: false,
            fast_hold: false,
            rewind_hold: false,
            show_speed: false,
            speed_view: 0,
            refresh_min: 0,
            idle_min: 5,
            rewind_s: 120,
            milestones: true,
            sort: Sort::Name,
            quick_looks: true,
            by_speed: false,
            sixty: false,
            tuned: 1,
            run_ahead: 0,
            four_greys: false,
            direct: true,
            favourites: Default::default(),
            games: Default::default(),
            frame: 0,
            shell: 0,
            secret: false,
            greeted: false,
            asked: Default::default(),
            days: Default::default(),
            since: 0,
        }
    }
}

/// A settings file without the mark: from before it.
fn not_yet() -> u8 {
    0
}

pub const SPEEDS: [u32; 3] = [2, 3, 5];
/// What the options offer for the screen driven clean, the pause of a game left alone
/// (minutes; 0: never) and the rewind's length (seconds; 0: none).
pub const REFRESHES: [u32; 4] = [0, 1, 5, 15];
pub const IDLES: [u32; 4] = [5, 15, 0, 2];
pub const REWINDS: [u32; 3] = [120, 60, 0];

impl Settings {
    pub fn load(data: &Path) -> Settings {
        let mut s: Settings = std::fs::read(data.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if !SPEEDS.contains(&s.speed) {
            s.speed = 3;
        }
        if s.greys != 4 {
            s.greys = 8;
        }
        s.contrast = s.contrast.min(2);
        s.run_ahead = s.run_ahead.min(3);
        if s.tuned == 0 {
            (s.quick_looks, s.by_speed, s.tuned) = (true, false, 1);
        }
        if !REFRESHES.contains(&s.refresh_min) {
            s.refresh_min = 0;
        }
        if !IDLES.contains(&s.idle_min) {
            s.idle_min = 5;
        }
        if !REWINDS.contains(&s.rewind_s) {
            s.rewind_s = 120;
        }
        // (Shown, before there were ways to show it, was shown in full.)
        if std::mem::take(&mut s.show_speed) && s.speed_view == 0 {
            s.speed_view = 3;
        }
        s.speed_view = s.speed_view.min(3);
        s
    }
    /// Written down. While a game is open the options are its own: `shelf` has every
    /// other game's (as they were when it opened), and `game` is its key. A game whose
    /// options are the same as the others' keeps none, and follows them.
    pub fn save_for(&mut self, data: &Path, game: Option<(&str, Own)>) {
        let Some((key, shelf)) = game else {
            return self.save(data);
        };
        let own = Own::of(self);
        if own == shelf {
            self.games.remove(key);
        } else {
            self.games.insert(key.to_string(), own);
        }
        let mut out = self.clone();
        shelf.put(&mut out);
        out.save(data);
    }

    pub fn save(&self, data: &Path) {
        write_atomic(
            &data.join("settings.json"),
            &serde_json::to_vec(self).unwrap_or_default(),
        );
    }
}

/// "3 h 12 min", "12 min", "under a minute".
pub fn play_time(seconds: u64) -> String {
    let (h, m) = (seconds / 3600, seconds / 60 % 60);
    match (h, m) {
        (0, 0) => "under a minute".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_keeps_its_own_options() {
        let dir = std::env::temp_dir().join(format!("inkboy-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::default();
        let shelf = Own::of(&s);
        // Changed while the game is open: its own, the others' as they were.
        s.recompile = false;
        s.shade = 6;
        s.save_for(&dir, Some(("moss", shelf)));
        let kept = Settings::load(&dir);
        assert!(kept.recompile && kept.shade == crate::machine::DEFAULT_SHADE);
        assert_eq!(
            kept.games.get("moss"),
            Some(&Own {
                recompile: false,
                shade: 6,
                ..shelf
            })
        );
        // Put back as the others': it keeps none, and follows them.
        shelf.put(&mut s);
        s.save_for(&dir, Some(("moss", shelf)));
        assert!(Settings::load(&dir).games.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_lose_their_tags() {
        assert_eq!(
            clean_name("Lantern_Cove (USA, Europe) (Rev 1) [!]"),
            "Lantern Cove"
        );
        assert_eq!(clean_name("moss  runner"), "moss runner");
        assert_eq!(clean_name("(demo)"), "(demo)");
    }

    #[test]
    fn games_are_found_in_folders_and_sorted() {
        let dir = tempfile::tempdir().unwrap();
        let rom = crate::practice::rom();
        let mut color = rom.clone();
        color[0x143] = 0x80;
        color[0x14D] = color[0x134..=0x14C]
            .iter()
            .fold(0u8, |s, b| s.wrapping_sub(*b).wrapping_sub(1));
        std::fs::create_dir_all(dir.path().join("Games/more")).unwrap();
        std::fs::create_dir_all(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("Games/zebra (World).gb"), &rom).unwrap();
        std::fs::write(dir.path().join("Games/more/Apple.GBC"), &color).unwrap();
        std::fs::write(dir.path().join("Games/more/zebra (World).gb"), &rom).unwrap();
        std::fs::write(dir.path().join(".hidden/secret.gb"), &rom).unwrap();
        std::fs::write(dir.path().join("book.epub"), b"x").unwrap();
        std::fs::write(dir.path().join("broken.gb"), b"not a game").unwrap();
        let found = scan(dir.path());
        let names: Vec<_> = found.iter().map(|g| (g.name.as_str(), g.color)).collect();
        assert_eq!(
            names,
            [("Apple", true), ("broken", false), ("zebra", false)]
        );
        assert_eq!(found[0].key, "Apple.gbc");
    }

    #[test]
    fn times_read_well() {
        assert_eq!(play_time(59), "under a minute");
        assert_eq!(play_time(60 * 12 + 5), "12 min");
        assert_eq!(play_time(3 * 3600 + 12 * 60), "3 h 12 min");
        assert_eq!(play_time(7200), "2 h");
    }

    #[test]
    fn the_shelf_is_sorted_with_favourites_first() {
        let g = |name: &str, color: bool, advance: bool| Game {
            path: Some(PathBuf::from(format!("/b/{name}"))),
            name: name.into(),
            key: name.into(),
            color,
            advance,
        };
        let mut games = vec![
            g("Cove", true, false),
            g("Ant", false, true),
            g("Moss", false, false),
        ];
        let meta = |g: &Game| Meta {
            last_played: match g.name.as_str() {
                "Moss" => 30,
                "Cove" => 20,
                _ => 0,
            },
            seconds: match g.name.as_str() {
                "Ant" => 900,
                "Cove" => 10,
                _ => 5,
            },
            ..Meta::default()
        };
        let names = |gs: &[Game]| gs.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        let none = std::collections::BTreeSet::new();
        order(&mut games, Sort::Name, &none, meta);
        assert_eq!(names(&games), ["Ant", "Cove", "Moss"]);
        order(&mut games, Sort::Recent, &none, meta);
        assert_eq!(names(&games), ["Moss", "Cove", "Ant"]);
        order(&mut games, Sort::Played, &none, meta);
        assert_eq!(names(&games), ["Ant", "Cove", "Moss"]);
        order(&mut games, Sort::Console, &none, meta);
        assert_eq!(names(&games), ["Moss", "Cove", "Ant"]);
        let fav: std::collections::BTreeSet<String> = ["Cove".to_string()].into();
        order(&mut games, Sort::Name, &fav, meta);
        assert_eq!(names(&games), ["Cove", "Ant", "Moss"]);
    }
}
