//! What the front end needs of a console's core, whichever console it is.
//!
//! The front end (the shelf, the menus, the saves, the picture on the panel) plays every
//! game through [`Machine`]. A core is a crate of its own that knows nothing of Inkboy:
//! `inkboy-gb` for the Game Boy and Game Boy Color, `inkboy-gba` for the Game Boy Advance.
//! [`open`] picks the core for a game file.

use crate::core::GameBoy;
use inkboy_gba::Gba;

/// The buttons, as the front end holds them: one bit each. A core takes the ones it has.
pub mod button {
    pub const RIGHT: u16 = 0x01;
    pub const LEFT: u16 = 0x02;
    pub const UP: u16 = 0x04;
    pub const DOWN: u16 = 0x08;
    pub const A: u16 = 0x10;
    pub const B: u16 = 0x20;
    pub const SELECT: u16 = 0x40;
    pub const START: u16 = 0x80;
    /// The Game Boy Advance's shoulder buttons.
    pub const L: u16 = 0x100;
    pub const R: u16 = 0x200;
    /// How many there are.
    pub const COUNT: usize = 10;
}

/// The reader's time zone, as seconds ahead of UTC: for a cartridge clock that shows the
/// time of day (the Advance's). Set by the app when it starts.
pub static UTC_OFFSET: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// A console with a game in it.
/// How Game Boy Advance code is run (the options' RECOMPILER), from the next picture on:
/// interpreted (0), recompiled (1), or recompiled with each new block checked against the
/// interpreter (2).
static RECOMPILE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// How dark Game Boy Advance pictures are (the options' SHADES): a step of [`SHADES`].
static SHADE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(DEFAULT_SHADE);

/// The steps of SHADES, light to dark, and the first.
pub const SHADES: u8 = 9;
pub const DEFAULT_SHADE: u8 = 3;

pub fn set_shade(step: u8) {
    SHADE.store(step.min(SHADES - 1), std::sync::atomic::Ordering::Relaxed);
}

/// The darkening of a step of SHADES: 1 (the colours' own brightness) to 2.6.
fn gamma(step: u8) -> f32 {
    1.0 + 0.2 * step as f32
}

/// How many greys Game Boy Advance pictures have (the options' GREYS): 8, or the Game
/// Boy's 4.
static GREYS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(8);

pub fn set_greys(greys: u8) {
    GREYS.store(
        if greys == 4 { 4 } else { 8 },
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// How much of the light and the dark of Game Boy Advance pictures goes to plain white
/// and black (the options' CONTRAST): 0 to 2.
static CONTRAST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

pub fn set_contrast(step: u8) {
    CONTRAST.store(step.min(2), std::sync::atomic::Ordering::Relaxed);
}

/// How the Advance is tuned for speed (the options' ACCURACY, LINES and WAIT STATES):
/// bits for Fast mode, half the lines drawn, and no wait states.
static TUNING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_tuning(fast: bool, half_lines: bool, no_waits: bool) {
    TUNING.store(
        fast as u8 | (half_lines as u8) << 1 | (no_waits as u8) << 2,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Whether the Advance measures where its time goes (the speed meter's ADVANCED view
/// shows it): otherwise it leaves the clock alone, which is dear to read on the reader.
static TIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_timed(on: bool) {
    TIMED.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_recompile(on: bool, checked: bool) {
    RECOMPILE.store(
        if !on {
            0
        } else if checked {
            2
        } else {
            1
        },
        std::sync::atomic::Ordering::Relaxed,
    );
}

pub trait Machine: Send {
    /// The picture's size, in the console's own dots.
    fn size(&self) -> (usize, usize);
    /// How long one picture of the game takes, in microseconds.
    fn frame_us(&self) -> u64;
    /// A colour console: shown in greys made from its colours.
    fn is_color(&self) -> bool;
    /// The title the game file gives itself.
    fn title(&self) -> String;
    /// The buttons held now (bits of [`button`]).
    fn set_buttons(&mut self, held: u16);
    /// The time (seconds since 1970, UTC), for a game with a clock in its cartridge.
    fn set_clock(&mut self, unix: i64);
    /// Run one picture of the game; `draw`: draw it (else only run it, which is quicker).
    fn run_frame(&mut self, draw: bool);
    /// The last picture drawn, as greys (0 black to 255 white), `size()` dots.
    fn grey(&self, out: &mut [u8]);
    /// The game's own save file, when it changed since the last call.
    fn changed_save(&mut self) -> Option<Vec<u8>>;
    /// Everything, to go on later from this exact moment.
    fn save_state(&mut self) -> Vec<u8>;
    /// Back to a moment kept with [`save_state`](Self::save_state).
    fn load_state(&mut self, data: &[u8]) -> Result<(), String>;
    /// What the recompiler's self-check found unlike the interpreter, since last asked.
    fn take_log(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// What the core counted and timed for the speed shown since last asked.
    fn take_tally(&mut self) -> Option<inkboy_gba::Tally> {
        None
    }
    /// The last picture in colour: red, green, blue for each dot.
    fn rgb(&self) -> Vec<u8>;
    /// A byte at an address of RetroAchievements' map of the console.
    fn ra_peek(&self, addr: u32) -> u8;
    /// Memory as the game reads it (1, 2 or 4 bytes): for cheats.
    fn mem_read(&mut self, addr: u32, bytes: u8) -> u32;
    /// Memory written as the game would: for cheats.
    fn mem_write(&mut self, addr: u32, bytes: u8, v: u32);
    /// A byte of a bank of work memory (the colour console's): for cheats.
    fn mem_write_bank(&mut self, addr: u32, _bank: u8, v: u8) {
        self.mem_write(addr, 1, v as u32)
    }
    /// The game's program changed where a Game Genie would; what was there before.
    fn patch(&mut self, _addr: u16, _v: u8, _compare: Option<u8>) -> Vec<(usize, u8)> {
        Vec::new()
    }
    /// The program put back as it was.
    fn unpatch(&mut self, _was: &[(usize, u8)]) {}
}

/// A colour of 5 bits each (red in the low bits) as 8 bits each.
fn rgb15(c: u16) -> [u8; 3] {
    let f = |v: u16| ((v & 31) << 3 | (v & 31) >> 2) as u8;
    [f(c), f(c >> 5), f(c >> 10)]
}

/// Whether a game file is for the Game Boy Advance: by its name, else by its header.
pub fn is_advance(path_hint: &str, rom: &[u8]) -> bool {
    let lower = path_hint.to_ascii_lowercase();
    lower.ends_with(".gba")
        || (!lower.ends_with(".gb") && !lower.ends_with(".gbc") && inkboy_gba::header_ok(rom))
}

/// The console for a game file, with its save file if it has one.
pub fn open(path_hint: &str, rom: Vec<u8>, sav: Option<&[u8]>) -> Result<Box<dyn Machine>, String> {
    if is_advance(path_hint, &rom) {
        let mut gba = Gba::new(rom, sav)?;
        // Its picture is drawn on a thread of its own, on the core that waits for the
        // panel, while the game runs on (when the reader has two).
        gba.draw_aside(std::thread::available_parallelism().is_ok_and(|n| n.get() > 1));
        return Ok(Box::new(gba));
    }
    let gb = GameBoy::new(rom, sav).map_err(|e| e.text())?;
    Ok(Box::new(gb))
}

impl Machine for GameBoy {
    fn size(&self) -> (usize, usize) {
        (crate::core::W, crate::core::H)
    }
    fn frame_us(&self) -> u64 {
        // 70224 clocks of 4.194304 MHz: 59.73 pictures a second.
        16_743
    }
    fn is_color(&self) -> bool {
        GameBoy::is_color(self)
    }
    fn title(&self) -> String {
        GameBoy::title(self)
    }
    fn set_buttons(&mut self, held: u16) {
        // The Game Boy's eight are the same bits.
        GameBoy::set_buttons(self, held as u8)
    }
    fn set_clock(&mut self, unix: i64) {
        GameBoy::set_clock_local(
            self,
            unix,
            UTC_OFFSET.load(std::sync::atomic::Ordering::Relaxed) as i64,
        )
    }
    fn run_frame(&mut self, draw: bool) {
        GameBoy::run_frame(self, draw)
    }
    fn grey(&self, out: &mut [u8]) {
        GameBoy::grey(self, out)
    }
    fn changed_save(&mut self) -> Option<Vec<u8>> {
        GameBoy::changed_save(self)
    }
    fn save_state(&mut self) -> Vec<u8> {
        GameBoy::save_state(self)
    }
    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        GameBoy::load_state(self, data).map_err(|e| e.text().to_string())
    }
    fn mem_read(&mut self, addr: u32, _bytes: u8) -> u32 {
        self.peek(addr as u16) as u32
    }
    fn ra_peek(&self, addr: u32) -> u8 {
        GameBoy::ra_peek(self, addr)
    }
    fn rgb(&self) -> Vec<u8> {
        let color = self.is_color();
        self.frame()
            .iter()
            .flat_map(|&c| {
                if color {
                    rgb15(c)
                } else {
                    let g = [255, 170, 85, 0][c as usize & 3];
                    [g, g, g]
                }
            })
            .collect()
    }
    fn mem_write(&mut self, addr: u32, _bytes: u8, v: u32) {
        self.poke(addr as u16, v as u8)
    }
    fn mem_write_bank(&mut self, addr: u32, bank: u8, v: u8) {
        self.poke_bank(addr as u16, bank, v)
    }
    fn patch(&mut self, addr: u16, v: u8, compare: Option<u8>) -> Vec<(usize, u8)> {
        GameBoy::patch(self, addr, v, compare)
    }
    fn unpatch(&mut self, was: &[(usize, u8)]) {
        GameBoy::unpatch(self, was)
    }
}

impl Machine for Gba {
    fn size(&self) -> (usize, usize) {
        (inkboy_gba::W, inkboy_gba::H)
    }
    fn frame_us(&self) -> u64 {
        // 280896 clocks of 16.78 MHz: 59.73 pictures a second, as the Game Boy.
        16_743
    }
    fn is_color(&self) -> bool {
        true
    }
    fn title(&self) -> String {
        Gba::title(self)
    }
    fn set_buttons(&mut self, held: u16) {
        use inkboy_gba::key;
        let map = [
            (button::RIGHT, key::RIGHT),
            (button::LEFT, key::LEFT),
            (button::UP, key::UP),
            (button::DOWN, key::DOWN),
            (button::A, key::A),
            (button::B, key::B),
            (button::SELECT, key::SELECT),
            (button::START, key::START),
            (button::L, key::L),
            (button::R, key::R),
        ];
        let keys = map
            .iter()
            .filter(|(b, _)| held & b != 0)
            .fold(0, |k, (_, g)| k | g);
        Gba::set_keys(self, keys)
    }
    fn set_clock(&mut self, unix: i64) {
        // The clock shows the time of day where the reader is.
        Gba::set_clock(
            self,
            unix + UTC_OFFSET.load(std::sync::atomic::Ordering::Relaxed) as i64,
        )
    }
    fn run_frame(&mut self, draw: bool) {
        let mode = RECOMPILE.load(std::sync::atomic::Ordering::Relaxed);
        let want = mode > 0;
        if want != self.recompiled() {
            if want {
                self.recompile()
            } else {
                self.interpret()
            }
        }
        if want && (mode == 2) != self.checking() {
            self.set_checking(mode == 2);
        }
        let tuning = TUNING.load(std::sync::atomic::Ordering::Relaxed);
        self.set_fast(tuning & 1 != 0);
        self.set_half_lines(tuning & 2 != 0);
        self.set_no_waits(tuning & 4 != 0);
        self.set_timed(TIMED.load(std::sync::atomic::Ordering::Relaxed));
        Gba::run_frame(self, draw)
    }
    fn grey(&self, out: &mut [u8]) {
        use std::sync::atomic::Ordering::Relaxed;
        Gba::grey_in(
            self,
            out,
            gamma(SHADE.load(Relaxed)),
            GREYS.load(Relaxed) as usize,
            CONTRAST.load(Relaxed),
        )
    }
    fn changed_save(&mut self) -> Option<Vec<u8>> {
        Gba::changed_save(self)
    }
    fn save_state(&mut self) -> Vec<u8> {
        Gba::save_state(self)
    }
    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        Gba::load_state(self, data)
    }
    fn mem_read(&mut self, addr: u32, bytes: u8) -> u32 {
        self.cheat_read(addr, bytes)
    }
    fn ra_peek(&self, addr: u32) -> u8 {
        Gba::ra_peek(self, addr)
    }
    fn rgb(&self) -> Vec<u8> {
        self.frame().iter().flat_map(|&c| rgb15(c)).collect()
    }
    fn take_log(&mut self) -> Vec<String> {
        Gba::take_log(self)
    }
    fn take_tally(&mut self) -> Option<inkboy_gba::Tally> {
        Some(Gba::take_tally(self))
    }
    fn mem_write(&mut self, addr: u32, bytes: u8, v: u32) {
        self.cheat_write(addr, bytes, v)
    }
}
