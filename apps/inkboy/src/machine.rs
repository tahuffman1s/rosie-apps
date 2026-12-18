//! What the front end needs of a console's core, whichever console it is.
//!
//! The front end (the shelf, the menus, the saves, the picture on the panel) plays every
//! game through [`Machine`]. A core is a crate of its own that knows nothing of Inkboy:
//! `inkboy-gb` for the Game Boy and Game Boy Color. [`open`] picks the core for a game file.

use crate::core::GameBoy;

/// The buttons, as the front end holds them: one bit each. A core takes the ones it has.
pub mod button {
    pub use crate::core::button::*;
}

/// A console with a game in it.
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
    fn set_buttons(&mut self, held: u8);
    /// The time of day, for a game with a clock in its cartridge.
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

/// The console for a game file, with its save file if it has one.
pub fn open(path_hint: &str, rom: Vec<u8>, sav: Option<&[u8]>) -> Result<Box<dyn Machine>, String> {
    let _ = path_hint;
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
    fn set_buttons(&mut self, held: u8) {
        GameBoy::set_buttons(self, held)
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
