//! Inkboy's Game Boy Advance core: the ARM7TDMI processor, memory, the picture, timers, DMA
//! and the cartridge's save, with the BIOS's calls done in Rust. It knows nothing of the
//! front end: it runs a picture at a time and hands back its colours or greys.
//!
//! The processor is interpreted here, an instruction at a time; a recompiler that turns the
//! game's code into the reader's own goes over it, as a quicker way to the same results.

mod bios;
mod bus;
mod cpu;
mod jit;
mod ppu;
mod rtc;
mod save;
mod snap;

use bus::Bus;
use cpu::Cpu;
use snap::Snap;

pub use save::Kind as SaveKind;

/// The picture's size.
pub const W: usize = ppu::W;
pub const H: usize = ppu::H;

/// Clocks in a picture (228 lines of 1232) at 16.78 MHz: 59.73 pictures a second.
pub const FRAME_CLOCKS: u64 = 280_896;

/// The buttons, one bit each as the console has them (KEYINPUT, set while held).
pub mod key {
    pub const A: u16 = 1 << 0;
    pub const B: u16 = 1 << 1;
    pub const SELECT: u16 = 1 << 2;
    pub const START: u16 = 1 << 3;
    pub const RIGHT: u16 = 1 << 4;
    pub const LEFT: u16 = 1 << 5;
    pub const UP: u16 = 1 << 6;
    pub const DOWN: u16 = 1 << 7;
    pub const R: u16 = 1 << 8;
    pub const L: u16 = 1 << 9;
}

/// The start of a save state, and its version.
const MAGIC: &[u8; 4] = b"IBGA";
const VERSION: u8 = 1;

pub struct Gba {
    cpu: Cpu,
    bus: Bus,
    /// The recompiler, on an ARM processor (unless `INKBOY_GBA_INTERPRET` is set).
    jit: Option<jit::Jit>,
}

impl Gba {
    /// A console with the game `rom` in it, and its save if it has one.
    pub fn new(rom: Vec<u8>, sav: Option<&[u8]>) -> Result<Gba, String> {
        if rom.len() < 0xC0 {
            return Err("This file is too short to be a Game Boy Advance game.".into());
        }
        if rom.len() > 0x0200_0000 {
            return Err("This file is too long to be a Game Boy Advance game.".into());
        }
        let kind = save::detect(&rom);
        let save = save::Save::new(kind, sav);
        let jit = if std::env::var_os("INKBOY_GBA_INTERPRET").is_some() { None } else { jit::Jit::new() };
        let mut bus = Bus::new(rom, save);
        // Until the front end says the time of day: the world's (UTC).
        bus.rtc.now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        Ok(Gba { cpu: Cpu::new(), bus, jit })
    }

    /// Whether the game's code is recompiled (else interpreted).
    pub fn recompiled(&self) -> bool {
        self.jit.is_some()
    }

    /// Leave the code to the interpreter from now on (for comparing the two).
    pub fn interpret(&mut self) {
        self.jit = None;
    }

    /// Recompile the code again from now on, where the reader's processor can.
    pub fn recompile(&mut self) {
        if self.jit.is_none() {
            self.jit = jit::Jit::new();
            self.bus.code_pages.fill(false);
            self.bus.dirty.clear();
        }
    }

    /// The title in the game's header.
    pub fn title(&self) -> String {
        header_title(&self.bus.rom)
    }

    /// What kind of save the game has.
    pub fn save_kind(&self) -> SaveKind {
        self.bus.save.kind
    }

    /// The buttons held now (bits of [`key`]).
    pub fn set_keys(&mut self, held: u16) {
        self.bus.set_keys(held & 0x3FF);
    }

    /// Run until the next picture is finished; `draw`: draw it (else only run, quicker).
    pub fn run_frame(&mut self, draw: bool) {
        self.bus.draw = draw;
        self.bus.frame_done = false;
        let limit = self.bus.cycles + FRAME_CLOCKS * 2;
        while !self.bus.frame_done && self.bus.cycles < limit {
            self.step();
        }
    }

    #[inline]
    fn step(&mut self) {
        let (cpu, bus) = (&mut self.cpu, &mut self.bus);
        if bus.irq_due() && cpu.irq() {
            bus.halted = false;
        }
        if bus.halted {
            bus.skip();
        } else {
            // An interrupt on its way (it reaches the processor a few clocks after it is
            // asked for) comes between two instructions: one at a time till it does, as a
            // block cannot be broken into.
            let irq_coming = bus.irq_line && cpu.cpsr & cpu::I == 0 && bus.cycles < bus.irq_at;
            match &mut self.jit {
                Some(jit) if jit::compiles(cpu.next) && !irq_coming => {
                    jit.forget(bus);
                    bus.left_bios();
                    let clocks = jit.run(cpu, bus);
                    bus.cycles += clocks as u64;
                }
                _ => cpu.step(bus),
            }
            if let Some(n) = cpu.swi.take() {
                bios::call(cpu, bus, n);
            }
        }
        if bus.cycles >= bus.next_event {
            bus.events();
        }
    }

    /// The last picture, in the console's colours: 5 bits each of red, green and blue.
    pub fn frame(&self) -> &[u16] {
        &self.bus.ppu.frame
    }

    /// The last picture as greys, 0 black to 255 white, [`W`] by [`H`]: in the four greys
    /// of the Game Boy, as the front end shows the Game Boy Color's games. The Advance's
    /// colours are mostly light (its screen was dim), so their own brightness would look
    /// washed out: instead the colours the game has (its palettes, or the picture's own in
    /// the bitmap modes that have none) are split into four even shares by brightness, the
    /// darkest share black and the lightest white.
    pub fn grey(&self, out: &mut [u8]) {
        self.grey_shaded(out, 1.6);
    }

    /// [`grey`](Self::grey), darkened by `gamma`. The Advance's colours are mostly light
    /// (its screen was dim and unlit), so their own brightness looks washed out: they are
    /// darkened as that screen showed them (1 leaves them as they are, more is darker),
    /// each to the nearest of the four greys. The same for every picture, so the greys
    /// hold still as the picture changes, and the game's own fades show.
    pub fn grey_shaded(&self, out: &mut [u8], gamma: f32) {
        let ramp = ramp(gamma);
        for (o, c) in out.iter_mut().zip(&self.bus.ppu.frame) {
            *o = ramp[luma(*c) as usize];
        }
    }

    /// The game's save, when it changed since the last call.
    pub fn changed_save(&mut self) -> Option<Vec<u8>> {
        if !self.bus.save.dirty {
            return None;
        }
        self.bus.save.dirty = false;
        Some(self.bus.save.data.clone())
    }

    /// Everything, to go on later from this exact moment.
    pub fn save_state(&mut self) -> Vec<u8> {
        let mut s = Snap::writer();
        s.data.extend_from_slice(MAGIC);
        s.data.push(VERSION);
        self.cpu.snap(&mut s);
        self.bus.snap(&mut s);
        s.data
    }

    /// Back to a moment kept with [`save_state`](Self::save_state).
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        if data.len() < 5 || &data[..4] != MAGIC || data[4] != VERSION {
            return Err("This saved moment is not of this console.".into());
        }
        let backup = self.save_state();
        if let Some(jit) = &mut self.jit {
            jit.clear();
        }
        self.bus.code_pages.fill(false);
        self.bus.dirty.clear();
        if self.apply(&data[5..]) {
            self.bus.save.dirty = true;
            return Ok(());
        }
        self.apply(&backup[5..]);
        Err("This saved moment is cut short.".into())
    }

    fn apply(&mut self, data: &[u8]) -> bool {
        let mut s = Snap::reader(data);
        self.cpu.snap(&mut s);
        self.bus.snap(&mut s);
        !s.short
    }

    /// A register of the processor (for tests).
    pub fn reg(&self, n: usize) -> u32 {
        self.cpu.r[n]
    }

    /// Where the processor goes next (for tests).
    /// The time of day for the cartridge clock: seconds since 1970, in the reader's own
    /// time zone (as the clock shows them).
    pub fn set_clock(&mut self, local: i64) {
        self.bus.rtc.now = local;
    }

    /// A byte at an address of RetroAchievements' map of the console: its internal work
    /// memory, then the external (0x8000), then the cartridge's save memory (0x48000).
    pub fn ra_peek(&self, addr: u32) -> u8 {
        let b = &self.bus;
        let at = |m: &[u8], i: u32| m.get(i as usize).copied().unwrap_or(0);
        match addr {
            0..=0x7FFF => at(&b.iwram, addr),
            0x8000..=0x47FFF => at(&b.ewram, addr - 0x8000),
            0x48000..=0x57FFF => at(&b.save.data, addr - 0x48000),
            _ => 0,
        }
    }

    /// Read memory as the game would, without time passing: 1, 2 or 4 bytes. For cheats.
    pub fn cheat_read(&mut self, addr: u32, bytes: u8) -> u32 {
        match bytes {
            1 => self.bus.load8(addr) as u32,
            2 => self.bus.load16(addr & !1) as u32,
            _ => self.bus.load32(addr & !3),
        }
    }

    /// Write memory as the game would, without time passing: 1, 2 or 4 bytes. For cheats.
    pub fn cheat_write(&mut self, addr: u32, bytes: u8, v: u32) {
        match bytes {
            1 => self.bus.store8(addr, v as u8),
            2 => self.bus.store16(addr & !1, v as u16),
            _ => self.bus.store32(addr & !3, v),
        }
    }

    /// A word of work memory or the cartridge, as the game would read it (for tests).
    pub fn peek(&self, addr: u32) -> u32 {
        self.bus.peek32(addr)
    }

    pub fn pc(&self) -> u32 {
        self.cpu.next
    }
}

/// The grey of a colour as the eye sees it.
/// [`Gba::grey_shaded`]'s grey of each brightness.
fn ramp(gamma: f32) -> [u8; 256] {
    let mut out = [0u8; 256];
    for (l, o) in out.iter_mut().enumerate() {
        let v = (l as f32 / 255.0).powf(gamma);
        *o = [0, 85, 170, 255][(v * 3.0).round() as usize];
    }
    out
}

pub fn luma(c: u16) -> u8 {
    let (r, g, b) = ((c & 31) as u32, ((c >> 5) & 31) as u32, ((c >> 10) & 31) as u32);
    ((r * 77 + g * 150 + b * 29) * 255 / (31 * 256)) as u8
}

/// The title in a game's header, if the file has one.
pub fn header_title(rom: &[u8]) -> String {
    rom.get(0xA0..0xAC)
        .map(|t| t.iter().take_while(|b| **b != 0).map(|b| *b as char).collect::<String>())
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Whether a file looks like a Game Boy Advance game: its header's fixed byte is there and
/// its check sum adds up.
pub fn header_ok(rom: &[u8]) -> bool {
    if rom.len() < 0xC0 || rom[0xB2] != 0x96 {
        return false;
    }
    let sum = rom[0xA0..0xBD].iter().fold(0u8, |a, b| a.wrapping_sub(*b)).wrapping_sub(0x19);
    sum == rom[0xBD]
}


#[cfg(test)]
mod grey_tests {
    use super::*;

    #[test]
    fn light_colours_are_darkened_the_same_in_every_picture() {
        // Outlines, trees, grass, path, white.
        let at = [40, 106, 181, 220, 250];
        let light = ramp(1.6);
        assert_eq!(at.map(|l| light[l]), [0, 85, 170, 170, 255]);
        let dark = ramp(2.2);
        assert_eq!(at.map(|l| dark[l]), [0, 0, 85, 170, 255]);
    }
}
