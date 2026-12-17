//! A Game Boy and Game Boy Color, written for a slow processor and a screen that shows a
//! few pictures a second: no sound is made (the reader has no speaker), and frames nobody
//! will see are not drawn.

mod apu;
mod bus;
mod cart;
mod cpu;
mod ppu;
mod state;

pub use cart::{header_ok, LoadError};
pub use ppu::{H, W};
pub use state::StateError;

use bus::Bus;
use cart::Cart;
use cpu::Cpu;
use state::{Reader, Writer};

/// The buttons, as bits of the byte given to [`GameBoy::set_buttons`].
pub mod button {
    pub const RIGHT: u8 = 0x01;
    pub const LEFT: u8 = 0x02;
    pub const UP: u8 = 0x04;
    pub const DOWN: u8 = 0x08;
    pub const A: u8 = 0x10;
    pub const B: u8 = 0x20;
    pub const SELECT: u8 = 0x40;
    pub const START: u8 = 0x80;
}

const MAGIC: &[u8; 4] = b"INKB";
const VERSION: u8 = 2;

pub struct GameBoy {
    cpu: Cpu,
    bus: Bus,
}

impl GameBoy {
    /// Start a game from its file, with the game's own save if there is one.
    pub fn new(rom: Vec<u8>, sav: Option<&[u8]>) -> Result<GameBoy, LoadError> {
        let cart = Cart::new(rom, sav)?;
        Ok(GameBoy {
            cpu: Cpu::new(cart.cgb),
            bus: Bus::new(cart),
        })
    }

    pub fn is_color(&self) -> bool {
        self.bus.cgb
    }

    pub fn title(&self) -> String {
        self.bus.cart.title()
    }

    /// Whether the cartridge keeps a save of its own.
    pub fn has_battery(&self) -> bool {
        self.bus.cart.battery
    }

    pub fn set_buttons(&mut self, held: u8) {
        self.bus.set_buttons(held);
    }

    /// Tell the cartridge clock the time (seconds since 1970).
    pub fn set_clock(&mut self, unix: i64) {
        self.bus.cart.set_clock(unix);
    }

    /// Run until the next picture is complete (a sixtieth of a second of game time). With
    /// `draw` false the picture is not drawn, which is much faster.
    pub fn run_frame(&mut self, draw: bool) {
        self.bus.ppu.skip = !draw;
        self.bus.ppu.frame_done = false;
        while !self.bus.ppu.frame_done {
            self.cpu.step(&mut self.bus);
        }
    }

    /// The last drawn picture, [`W`] by [`H`]: 15-bit colour (red in the low bits) for a
    /// colour game, shades 0 (lightest) to 3 otherwise.
    pub fn frame(&self) -> &[u16] {
        &self.bus.ppu.frame
    }

    /// The last drawn picture as grey levels, white 255.
    pub fn grey(&self, out: &mut [u8]) {
        if self.bus.cgb {
            for (o, p) in out.iter_mut().zip(self.frame()) {
                let (r, g, b) = (*p as u32 & 31, *p as u32 >> 5 & 31, *p as u32 >> 10 & 31);
                // Luma, scaled from 0..31 to 0..255.
                *o = ((r * 77 + g * 150 + b * 29) * 255 / (31 * 256)) as u8;
            }
        } else {
            for (o, p) in out.iter_mut().zip(self.frame()) {
                *o = [255, 170, 85, 0][*p as usize & 3];
            }
        }
    }

    /// The game's own save file, when it changed since the last call.
    pub fn changed_save(&mut self) -> Option<Vec<u8>> {
        if self.bus.cart.take_dirty() {
            self.bus.cart.save_file()
        } else {
            None
        }
    }

    /// Everything, so the game can go on later from this exact moment.
    pub fn save_state(&mut self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes(MAGIC);
        w.u8(VERSION);
        w.u64(self.bus.cart.id);
        self.cpu.save(&mut w);
        self.bus.save(&mut w);
        w.0
    }

    /// Go back to a saved moment. On an error the game is left as it was.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), StateError> {
        let mut r = Reader::new(data);
        if r.take(4).map_err(|_| StateError::Format)? != MAGIC {
            return Err(StateError::Format);
        }
        let version = r.u8()?;
        if !(1..=VERSION).contains(&version) {
            return Err(StateError::Format);
        }
        if r.u64()? != self.bus.cart.id {
            return Err(StateError::OtherGame);
        }
        // Checked on a copy first: a damaged state must not leave half a machine behind.
        let before = self.save_state();
        let result = self.load_inner(&mut r, version).and_then(|_| {
            if r.done() {
                Ok(())
            } else {
                Err(StateError::Damaged)
            }
        });
        if result.is_err() {
            let mut r = Reader::new(&before[13..]);
            let _ = self.load_inner(&mut r, VERSION);
        }
        result
    }

    fn load_inner(&mut self, r: &mut Reader, version: u8) -> Result<(), StateError> {
        self.cpu.load(r)?;
        self.bus.load(r, version == 1)?;
        self.bus.halted = self.cpu.halted;
        Ok(())
    }

    /// Collect what the program sends down the link cable (test programs report this way).
    pub fn listen_serial(&mut self) {
        self.bus.serial_out = Some(Vec::new());
    }

    pub fn serial(&self) -> &[u8] {
        self.bus.serial_out.as_deref().unwrap_or(&[])
    }

    /// Run for at most `frames` pictures, or until the program executes `LD B,B`, which is
    /// how many test programs say they have finished: then the registers B, C, D, E, H
    /// and L are given (3, 5, 8, 13, 21, 34 for a pass).
    pub fn run_to_marker(&mut self, frames: u32) -> Option<[u8; 6]> {
        self.cpu.marker = false;
        self.bus.ppu.skip = true;
        for _ in 0..frames {
            self.bus.ppu.frame_done = false;
            while !self.bus.ppu.frame_done {
                self.cpu.step(&mut self.bus);
                if self.cpu.marker {
                    let c = &self.cpu;
                    return Some([c.b, c.c, c.d, c.e, c.h, c.l]);
                }
            }
        }
        None
    }

    /// Like [`GameBoy::run_to_marker`], drawing every picture on the way: for the test
    /// programs that are judged by what they show. True when the marker was reached.
    pub fn draw_to_marker(&mut self, frames: u32) -> bool {
        self.cpu.marker = false;
        self.bus.ppu.skip = false;
        for _ in 0..frames {
            self.bus.ppu.frame_done = false;
            while !self.bus.ppu.frame_done {
                self.cpu.step(&mut self.bus);
                if self.cpu.marker {
                    return true;
                }
            }
        }
        false
    }

    /// Draw every line dot by dot, as lines with a write in the middle of them always
    /// are. Much slower, and the same picture: tests use it to check just that.
    pub fn draw_exactly(&mut self, on: bool) {
        self.bus.ppu.exact = on;
    }

    /// A byte of video memory whatever the picture is doing (tests read text off it).
    pub fn vram(&self, addr: u16) -> u8 {
        self.bus.ppu.vram[addr as usize & 0x1FFF]
    }

    /// A byte of memory as the program would read it, without time passing (tests).
    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek(addr)
    }
}
