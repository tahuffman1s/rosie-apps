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
use state::{Layout, Reader, Writer};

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

/// Which console the game is put into. They differ in what the built-in start-up program
/// leaves behind, and the colour ones in their timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// The first Game Boys sold in Japan, with an older start-up program.
    Dmg0,
    Dmg,
    /// Game Boy Pocket.
    Mgb,
    /// Super Game Boy and Super Game Boy 2 (without their borders and colours).
    Sgb,
    Sgb2,
    /// The first Game Boy Color chip, whose boot program takes a little longer.
    Cgb0,
    /// Game Boy Color with a chip of revision B or C.
    CgbC,
    /// Game Boy Color with the last and most common chip, revision E.
    Cgb,
    /// Game Boy Advance playing a Game Boy cartridge.
    Agb,
}

impl Model {
    /// A colour console. Whether it runs in colour depends on the cartridge too.
    pub fn is_color(self) -> bool {
        matches!(self, Model::Cgb0 | Model::CgbC | Model::Cgb | Model::Agb)
    }

    fn code(self) -> u8 {
        self as u8
    }
}

/// The console a test program is written for, from its file name, or `None` when the
/// name says nothing (the cartridge header decides then). Where a name allows several,
/// the one this core follows best is taken.
///
/// Mooneye names end in `-dmg0`, `-mgb`, `-sgb`, `-cgb`, or a group: `-G` (Game Boy and
/// Pocket), `-S` (both Super Game Boys), `-C` (the colour consoles), `-A` (Advance).
/// The age programs carry `dmgC`, `cgbBCE` and the like, or `ncm..` for a plain
/// cartridge in a colour console.
pub fn model_for_test(name: &str) -> Option<Model> {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let mut parts = stem.split('-');
    let first = parts.next()?;
    let mut found: Option<Model> = None;
    // Earlier in this list is better followed.
    let rank = |m: Model| match m {
        Model::Dmg => 0,
        Model::Cgb => 1,
        Model::CgbC => 2,
        _ => 3,
    };
    for part in parts {
        let model = match part {
            "dmg0" => Model::Dmg0,
            "dmg" | "dmgABC" | "dmgABCmgb" | "dmgC" | "G" | "GS" => Model::Dmg,
            "mgb" => Model::Mgb,
            "sgb" | "S" => Model::Sgb,
            "sgb2" => Model::Sgb2,
            "cgbBC" | "ncmBC" => Model::CgbC,
            "cgb0" => Model::Cgb0,
            "cgb" | "cgbABCDE" | "cgbE" | "cgbBCE" | "ncmE" | "ncmBCE" | "C" => Model::Cgb,
            "A" => Model::Agb,
            _ => continue,
        };
        if found.is_none_or(|f| rank(model) < rank(f)) {
            found = Some(model);
        }
    }
    // One Mooneye program has its console in front.
    if found.is_none() && first.starts_with("mgb_") {
        found = Some(Model::Mgb);
    }
    // Blargg's programs about the first model's object memory bug are marked as running
    // on either console, but can only pass on the one that has the bug.
    if found.is_none() && name.contains("oam_bug") {
        found = Some(Model::Dmg);
    }
    found
}

const MAGIC: &[u8; 4] = b"INKB";
/// 3 since 0.5.1. Version 0.5.0 wrote 2 with the same layout; 0.3 and 0.4 wrote 2 with
/// an earlier one (see [`Layout`]).
const VERSION: u8 = 3;

pub struct GameBoy {
    cpu: Cpu,
    bus: Bus,
}

impl GameBoy {
    /// Start a game from its file, with the game's own save if there is one.
    pub fn new(rom: Vec<u8>, sav: Option<&[u8]>) -> Result<GameBoy, LoadError> {
        let cart = Cart::new(rom, sav)?;
        let model = if cart.cgb { Model::Cgb } else { Model::Dmg };
        Ok(GameBoy::start(cart, model))
    }

    /// Start a game in a console of choice: a colour game in a first Game Boy plays in
    /// four shades, and a colour console gives a plain game its stock colours.
    pub fn with_model(
        rom: Vec<u8>,
        sav: Option<&[u8]>,
        model: Model,
    ) -> Result<GameBoy, LoadError> {
        Ok(GameBoy::start(Cart::new(rom, sav)?, model))
    }

    fn start(cart: Cart, model: Model) -> GameBoy {
        GameBoy {
            cpu: Cpu::new(model, &cart),
            bus: Bus::new(cart, model),
        }
    }

    pub fn model(&self) -> Model {
        self.bus.model
    }

    /// Whether the picture is in colour (see [`GameBoy::frame`]).
    pub fn is_color(&self) -> bool {
        self.bus.model.is_color()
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
        self.bus.cart.set_clock(unix, 0);
    }

    /// Tell the cartridge clock the time, and how far the local time zone is ahead of UTC
    /// (s): a new clock starts at the local time of day.
    pub fn set_clock_local(&mut self, unix: i64, utc_offset: i64) {
        self.bus.cart.set_clock(unix, utc_offset);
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

    /// The last drawn picture, [`W`] by [`H`]: 15-bit colour (red in the low bits) on a
    /// colour console, shades 0 (lightest) to 3 otherwise.
    pub fn frame(&self) -> &[u16] {
        &self.bus.ppu.frame
    }

    /// The last drawn picture as grey levels, white 255.
    pub fn grey(&self, out: &mut [u8]) {
        if self.is_color() {
            // The four greys of the first console, as it would show the game: each palette's
            // colours ranked from light to dark (a colour game is drawn in four tones a
            // palette, as the first console's games are). The colours' own brightness would
            // be washed out: they are mostly light.
            let tones = tones(self.bus.ppu.colour_palettes());
            // (Dots come in runs of a colour: the one before is looked at first.)
            let mut last = None;
            for (o, p) in out.iter_mut().zip(self.frame()) {
                *o = match last {
                    Some((c, grey)) if c == *p => grey,
                    _ => {
                        let grey = match tones.binary_search_by_key(p, |t| t.0) {
                            Ok(i) => tones[i].1,
                            // A colour of a palette changed since it was drawn: its
                            // nearest grey.
                            Err(_) => [0, 85, 170, 255][(luma(*p) as usize * 3 + 127) / 255],
                        };
                        last = Some((*p, grey));
                        grey
                    }
                };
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
        w.u8(self.bus.model.code());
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
        let rest = &data[13..];
        // A 2 can be either of two layouts: the later one is tried first.
        let layouts: &[Layout] = match version {
            1 => &[Layout::First],
            2 => &[Layout::Current, Layout::Early],
            _ => &[Layout::Current],
        };
        // Checked on a copy first: a damaged state must not leave half a machine behind.
        let before = self.save_state();
        let mut first_error = None;
        for layout in layouts {
            match self.load_inner(&mut Reader::new(rest), *layout) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    first_error.get_or_insert(e);
                    let _ = self.load_inner(&mut Reader::new(&before[13..]), Layout::Current);
                }
            }
        }
        Err(first_error.unwrap_or(StateError::Damaged))
    }

    fn load_inner(&mut self, r: &mut Reader, layout: Layout) -> Result<(), StateError> {
        // A state goes on in the console it was saved in (the first versions knew two,
        // chosen by the cartridge as now).
        if layout == Layout::Current && r.u8()? != self.bus.model.code() {
            return Err(StateError::OtherGame);
        }
        self.cpu.load(r)?;
        self.bus.load(r, layout)?;
        self.bus.halted = self.cpu.halted;
        if r.done() {
            Ok(())
        } else {
            Err(StateError::Damaged)
        }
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

    /// A byte at an address of RetroAchievements' map of the console: the console's own
    /// addresses, then the colour console's work memory banks 2 to 7 (0x10000) and the
    /// cartridge's memory banks 1 to 15 (0x16000), whichever banks are switched in.
    pub fn ra_peek(&self, addr: u32) -> u8 {
        let b = &self.bus;
        let cart = |i: usize| b.cart.ram.get(i).copied().unwrap_or(0);
        match addr {
            0xA000..=0xBFFF => cart(addr as usize - 0xA000),
            0xC000..=0xCFFF => b.wram[addr as usize - 0xC000],
            0xD000..=0xDFFF => b.wram[0x1000 + addr as usize - 0xD000],
            0xE000..=0xFDFF => b.wram[(addr as usize - 0xE000) & 0x1FFF],
            0..=0xFFFF => b.peek(addr as u16),
            0x10000..=0x15FFF => b
                .wram
                .get(0x2000 + (addr as usize - 0x10000))
                .copied()
                .unwrap_or(0),
            0x16000..=0x33FFF => cart(0x2000 + (addr as usize - 0x16000)),
            _ => 0,
        }
    }

    /// Write a byte as the game would, without time passing: for cheats.
    pub fn poke(&mut self, addr: u16, v: u8) {
        self.bus.poke(addr, v)
    }

    /// Write a byte of work memory into a bank of the colour console's: for cheats.
    pub fn poke_bank(&mut self, addr: u16, bank: u8, v: u8) {
        self.bus.poke_bank(addr, bank, v)
    }

    /// Change the game's program where a Game Genie would: `addr` in each bank it can be
    /// read at, where the byte there is `compare` (if given). The bytes changed and what
    /// they were, to put them back with [`unpatch`](Self::unpatch).
    pub fn patch(&mut self, addr: u16, v: u8, compare: Option<u8>) -> Vec<(usize, u8)> {
        let rom = &mut self.bus.cart.rom;
        let spots: Vec<usize> = match addr {
            0..=0x3FFF => vec![addr as usize],
            0x4000..=0x7FFF => (0..rom.len() / 0x4000)
                .map(|b| b * 0x4000 + (addr as usize - 0x4000))
                .collect(),
            _ => Vec::new(),
        };
        let mut was = Vec::new();
        for at in spots {
            if at < rom.len() && compare.is_none_or(|c| rom[at] == c) {
                was.push((at, rom[at]));
                rom[at] = v;
            }
        }
        was
    }

    /// Put back bytes changed by [`patch`](Self::patch), the last first.
    pub fn unpatch(&mut self, was: &[(usize, u8)]) {
        for (at, v) in was.iter().rev() {
            if let Some(b) = self.bus.cart.rom.get_mut(*at) {
                *b = *v;
            }
        }
    }

    /// A byte of memory as the program would read it, without time passing (tests).
    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek(addr)
    }
}

/// A colour's brightness, 0 (black) to 255 (white).
fn luma(p: u16) -> u32 {
    let (r, g, b) = (p as u32 & 31, p as u32 >> 5 & 31, p as u32 >> 10 & 31);
    (r * 77 + g * 150 + b * 29) * 255 / (31 * 256)
}

/// The grey of every colour in `palettes`, sorted by colour: its rank in its palette, from
/// light to dark, as one of the first console's four greys, but never lighter than its own
/// brightness and at most one grey darker. An object's colour 0 is never
/// drawn, so its palette is ranked by its other three (light, middle, black). A colour that
/// is black or white keeps it; a palette of one colour is that colour's nearest grey. The
/// first palette a colour is in decides (the background's before the objects').
fn tones<'a>(palettes: impl Iterator<Item = (&'a [u16], bool)>) -> Vec<(u16, u8)> {
    let mut out: Vec<(u16, u8)> = Vec::with_capacity(64);
    for (pal, obj) in palettes {
        let used = if obj { &pal[1..] } else { pal };
        let flat = used.iter().all(|c| luma(*c) == luma(used[0]));
        for &c in used {
            if out.iter().any(|t| t.0 == c) {
                continue;
            }
            let l = luma(c);
            let grey = if l <= 24 {
                0
            } else if l >= 247 || flat {
                [0, 85, 170, 255][(l as usize * 3 + 127) / 255]
            } else {
                let lighter = used.iter().filter(|o| luma(**o) > l).count();
                let ranked: u8 = if obj {
                    [255, 170, 0][lighter]
                } else {
                    [255, 170, 85, 0][lighter]
                };
                // Never lighter than its own brightness, and at most one grey darker.
                let own = [0u8, 85, 170, 255][(l as usize * 3 + 127) / 255];
                ranked.clamp(own.saturating_sub(85), own)
            };
            out.push((c, grey));
        }
    }
    out.sort_unstable_by_key(|t| t.0);
    out
}

#[cfg(test)]
mod tone_tests {
    use super::*;

    fn rgb(r: u16, g: u16, b: u16) -> u16 {
        r | g << 5 | b << 10
    }

    /// A program that waits, halted, for each picture's blank; with `timer`, the timer runs
    /// and interrupts too.
    fn waiting(colour: bool, timer: bool) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x40] = 0xD9; // the blank's interrupt: RETI
        rom[0x50] = 0xD9; // the timer's
        rom[0x100..0x103].copy_from_slice(&[0xC3, 0x50, 0x01]); // JP 0x150
        rom[0x143] = if colour { 0x80 } else { 0 };
        let mut sum = 0u8;
        for b in &rom[0x134..=0x14C] {
            sum = sum.wrapping_sub(*b).wrapping_sub(1);
        }
        rom[0x14D] = sum;
        let ie = if timer { 5 } else { 1 };
        #[rustfmt::skip]
        let program = [
            0x3E, 0x05, 0xE0, 0x07,   // LD A,5; LDH (07),A: the timer, at its quickest
            0x3E, ie, 0xE0, 0xFF,     // LDH (FF),A: the interrupts let in
            0xFB,                     // EI
            0x76, 0x18, 0xFD,         // HALT; JR to it
        ];
        let at = if timer { 0 } else { 4 };
        rom[0x150..0x150 + program.len() - at].copy_from_slice(&program[at..]);
        rom
    }

    #[test]
    fn a_halted_processor_passes_its_idle_cycles_at_once_as_one_by_one() {
        for (colour, timer) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut quick = GameBoy::new(waiting(colour, timer), None).unwrap();
            let mut slow = GameBoy::new(waiting(colour, timer), None).unwrap();
            slow.bus.no_doze = true;
            for picture in 0..40 {
                quick.run_frame(picture % 2 == 0);
                slow.run_frame(picture % 2 == 0);
                assert!(
                    quick.save_state() == slow.save_state(),
                    "picture {picture}, colour {colour}, timer {timer}"
                );
            }
            // (A picture ends as its blank wakes the program: it is in its loop, or in
            // the interrupt.)
            assert!(quick.cpu.pc < 0x160, "the program waits in its loop");
        }
    }

    #[test]
    fn a_colour_game_is_shown_in_the_first_consoles_greys() {
        let white = rgb(31, 31, 31);
        let pale_green = rgb(24, 31, 22);
        let pale_blue = rgb(20, 24, 31);
        let black = rgb(0, 0, 0);
        let bg = [white, pale_green, pale_blue, black];
        let obj = [white, white, rgb(16, 16, 16), black];
        let t = tones([(&bg[..], false), (&obj[..], true)].into_iter());
        let grey = |c: u16| t[t.binary_search_by_key(&c, |x| x.0).unwrap()].1;
        // White and black stay; the pale colours, washed out by their brightness, are the
        // light and dark greys, at most a grey darker than their own.
        assert_eq!((grey(white), grey(black)), (255, 0));
        assert_eq!(grey(pale_green), 170);
        assert_eq!(grey(pale_blue), 85);
        // An object's middle grey is never lighter than it is.
        assert!(grey(rgb(16, 16, 16)) <= 85 + 85);
    }
}
