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
/// Whether Game Boy Advance code is recompiled (the options' RECOMPILER), from the next
/// picture on.
static RECOMPILE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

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

pub fn set_recompile(on: bool) {
    RECOMPILE.store(on, std::sync::atomic::Ordering::Relaxed);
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
}

/// Whether a game file is for the Game Boy Advance: by its name, else by its header.
pub fn is_advance(path_hint: &str, rom: &[u8]) -> bool {
    let lower = path_hint.to_ascii_lowercase();
    lower.ends_with(".gba") || (!lower.ends_with(".gb") && !lower.ends_with(".gbc") && inkboy_gba::header_ok(rom))
}

/// The console for a game file, with its save file if it has one.
pub fn open(path_hint: &str, rom: Vec<u8>, sav: Option<&[u8]>) -> Result<Box<dyn Machine>, String> {
    if is_advance(path_hint, &rom) {
        return Ok(Box::new(Gba::new(rom, sav)?));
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
        GameBoy::set_clock(self, unix)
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
        let keys = map.iter().filter(|(b, _)| held & b != 0).fold(0, |k, (_, g)| k | g);
        Gba::set_keys(self, keys)
    }
    fn set_clock(&mut self, unix: i64) {
        // The clock shows the time of day where the reader is.
        Gba::set_clock(self, unix + UTC_OFFSET.load(std::sync::atomic::Ordering::Relaxed) as i64)
    }
    fn run_frame(&mut self, draw: bool) {
        let want = RECOMPILE.load(std::sync::atomic::Ordering::Relaxed);
        if want != self.recompiled() {
            if want { self.recompile() } else { self.interpret() }
        }
        Gba::run_frame(self, draw)
    }
    fn grey(&self, out: &mut [u8]) {
        Gba::grey_shaded(self, out, gamma(SHADE.load(std::sync::atomic::Ordering::Relaxed)))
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
}
