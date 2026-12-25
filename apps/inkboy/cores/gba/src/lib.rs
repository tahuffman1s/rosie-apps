//! Inkboy's Game Boy Advance core: the ARM7TDMI processor, memory, the picture, timers, DMA
//! and the cartridge's save, with the BIOS's calls done in Rust. It knows nothing of the
//! front end: it runs a picture at a time and hands back its colours or greys.
//!
//! The processor is interpreted here, an instruction at a time; a recompiler that turns the
//! game's code into the reader's own goes over it, as a quicker way to the same results.

mod bios;
mod bus;
mod cpu;
mod idle;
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

/// What the core counted and timed for the speed shown: see `Bus::tally`, `Bus::dirtied`
/// and `Bus::spent`; then how much code the recompiler has made (KB), and whether there
/// is one.
#[derive(Clone, Copy, Default)]
pub struct Tally {
    pub counts: [u32; 10],
    pub dirtied: u32,
    pub spent_ns: [u64; 8],
    pub code_kb: u32,
    pub recompiles: bool,
}

// (In this order, the processor and the bus side by side: recompiled code reaches both by
// one pointer, see `jit::bus_at`.)
#[repr(C)]
pub struct Gba {
    cpu: Cpu,
    bus: Bus,
    /// The recompiler, on an ARM processor (unless `INKBOY_GBA_INTERPRET` is set).
    jit: Option<jit::Jit>,
    /// Recompiled code ran last: the interpreter's pipeline is not what is in memory.
    jit_ran: bool,
    /// Blocks checked, and those whose clocks came out unlike the interpreter's; the last
    /// one's difference.
    pub checked: (u64, u64),
    /// Check every block each time it runs, not only the first (for tests: slow).
    pub check_all: bool,
    clock_slip: u64,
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
        let jit = if std::env::var_os("INKBOY_GBA_INTERPRET").is_some() {
            None
        } else {
            jit::Jit::new()
        };
        let mut bus = Bus::new(rom, save);
        // Until the front end says the time of day: the world's (UTC).
        bus.rtc.now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let mut gba = Gba {
            cpu: Cpu::new(),
            bus,
            jit,
            jit_ran: false,
            checked: (0, 0),
            check_all: false,
            clock_slip: 0,
        };
        // (For the tests: Fast mode from the start.)
        if std::env::var_os("INKBOY_GBA_FAST").is_some() {
            gba.set_fast(true);
        }
        Ok(gba)
    }

    /// Whether the game's code is recompiled (else interpreted).
    pub fn recompiled(&self) -> bool {
        self.jit.is_some()
    }

    /// Leave the code to the interpreter from now on (for comparing the two).
    pub fn interpret(&mut self) {
        self.jit = None;
        if std::mem::take(&mut self.jit_ran) {
            self.cpu.resync(&self.bus);
        }
    }

    /// Whether each block of recompiled code is checked against the interpreter the first
    /// time it runs (see `check_block`).
    pub fn checking(&self) -> bool {
        self.jit.as_ref().is_some_and(|j| j.verify)
    }

    /// Check each new block against the interpreter from now on (or not). Blocks made
    /// before are trusted as they are.
    pub fn set_checking(&mut self, on: bool) {
        if let Some(j) = self.jit.as_mut() {
            j.verify = on;
        }
    }

    /// Fast mode (or Accurate, the default): recompiled code keeps less exactly to the
    /// console's clock, for speed. Interrupts and timers come at the end of the block
    /// they fall in, the cartridge read as data costs the same each time, and a game's
    /// known wait for the next interrupt (see `idle`) is skipped. The interpreter is the
    /// same either way.
    pub fn set_fast(&mut self, on: bool) {
        let idle = if on {
            idle::loop_of(self.bus.rom.get(0xAC..0xB0).unwrap_or(&[])).unwrap_or(0)
        } else {
            0
        };
        if self.bus.fast != on || self.bus.idle_loop != idle {
            self.bus.fast = on;
            self.bus.idle_loop = idle;
            // (Blocks are made otherwise.)
            self.bus.waits_changed = true;
        }
    }

    /// (For the tests: a wait loop for Fast mode to skip, at `at`.)
    #[doc(hidden)]
    pub fn set_idle_loop(&mut self, at: u32) {
        self.bus.idle_loop = at;
        self.bus.waits_changed = true;
    }

    pub fn fast(&self) -> bool {
        self.bus.fast
    }

    /// Whether the game has a known wait loop Fast mode skips.
    pub fn has_idle_loop(&self) -> bool {
        idle::loop_of(self.bus.rom.get(0xAC..0xB0).unwrap_or(&[])).is_some()
    }

    /// Every other line of the picture drawn, and the one after it the same: half the
    /// drawing, and half the detail up and down.
    pub fn set_half_lines(&mut self, on: bool) {
        self.bus.ppu.set_half(on);
    }

    /// Memory with no wait states: the cartridge and the slower work memory as quick as
    /// the rest. A game that slows down on the console in busy moments does less so; the
    /// reader has more to do for it.
    pub fn set_no_waits(&mut self, on: bool) {
        self.bus.set_no_waits(on);
    }

    /// Recompile the code again from now on, where the reader's processor can.
    pub fn recompile(&mut self) {
        if self.jit.is_none() {
            self.jit = jit::Jit::new();
            self.bus.no_code();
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
    /// Clocks since power on (for tests).
    pub fn clocks(&self) -> u64 {
        self.bus.cycles
    }

    pub fn set_keys(&mut self, held: u16) {
        self.bus.set_keys(held & 0x3FF);
    }

    /// Run until the next picture is finished; `draw`: draw it (else only run, quicker).
    /// Draw the picture on a thread of its own while the game runs on (see `ppu::Aside`),
    /// or line by line in the game's own time. The pictures are the same.
    /// Whether where the time goes is measured for [`take_tally`](Self::take_tally) (its
    /// `spent_ns`): off, the clock is not read while the game runs.
    pub fn set_timed(&mut self, on: bool) {
        self.bus.timed = on;
    }

    pub fn draw_aside(&mut self, on: bool) {
        self.bus.ppu.set_aside(on);
    }

    pub fn run_frame(&mut self, draw: bool) {
        self.bus.draw = draw;
        if draw {
            self.bus.harden();
        }
        self.bus.frame_done = false;
        let limit = self.bus.cycles + FRAME_CLOCKS * 2;
        let t = self.bus.timed.then(std::time::Instant::now);
        while !self.bus.frame_done && self.bus.cycles < limit {
            self.step();
        }
        if let Some(t) = t {
            self.bus.spent[3] += t.elapsed().as_nanos() as u64;
        }
    }

    #[inline]
    fn step(&mut self) {
        let mut check = false;
        {
            let (cpu, bus) = (&mut self.cpu, &mut self.bus);
            if bus.irq_due() {
                // The instruction it comes before is fetched all the same, and thrown
                // away.
                let fetch = bus.code_cost(cpu.next, cpu.thumb()) as u64;
                if cpu.irq() {
                    bus.halted = false;
                    bus.idle(fetch);
                }
            }
            if bus.halted {
                bus.skip();
            } else {
                // An interrupt on its way (it reaches the processor a few clocks after it
                // is asked for) comes between two instructions: one at a time till it does,
                // as a block cannot be broken into.
                // The same for a DMA a write started, which takes the bus two clocks on.
                let irq_coming = bus.irq_line && cpu.cpsr & cpu::I == 0 && bus.cycles < bus.irq_at
                    || bus.dma_coming();
                let jit_ran = &mut self.jit_ran;
                let recompiles = self.jit.is_some();
                let check_all = self.check_all;
                let interpret = |cpu: &mut Cpu, bus: &mut Bus, jit_ran: &mut bool| {
                    // (An interrupt taken since has jumped: the step refills, and counts it.)
                    if std::mem::take(jit_ran) && !cpu.flushed {
                        if cpu.next < 0x4000 {
                            // The BIOS only shows itself to a fetch: the refill again, its
                            // clocks (counted by the block that jumped there) taken off.
                            let clocks = bus.cycles;
                            cpu.fill(bus);
                            bus.cycles = clocks;
                        } else {
                            cpu.resync(bus);
                        }
                    }
                    bus.tally[0] = bus.tally[0].wrapping_add(1);
                    cpu.step(bus);
                };
                let near = match &self.jit {
                    Some(jit) if jit::compiles(cpu.next) && !irq_coming => jit.near(bus, cpu),
                    _ => jit::Near::Yes,
                };
                // Too near for the block there: a short one, if that ends in time.
                let near = match &mut self.jit {
                    Some(jit) if near == jit::Near::Short => {
                        jit.forget(bus);
                        if jit.short(bus, cpu) {
                            near
                        } else {
                            jit::Near::Yes
                        }
                    }
                    _ => near,
                };
                match &mut self.jit {
                    Some(jit) if near == jit::Near::No => {
                        jit.forget(bus);
                        let (unchecked, bad) = jit.status(bus, cpu);
                        if bad {
                            interpret(cpu, bus, jit_ran);
                        } else if unchecked || check_all {
                            check = true;
                        } else {
                            bus.left_bios();
                            let clocks = jit.run(cpu, bus, false);
                            bus.cycles += clocks as u64;
                            *jit_ran = true;
                        }
                    }
                    Some(jit) if near == jit::Near::Short => {
                        bus.left_bios();
                        let clocks = jit.run(cpu, bus, true);
                        bus.cycles += clocks as u64;
                        *jit_ran = true;
                    }
                    _ => {
                        bus.sample = bus.sample.wrapping_add(1);
                        let t = (bus.timed && bus.sample & 7 == 0).then(std::time::Instant::now);
                        interpret(cpu, bus, jit_ran);
                        // And on, while the next turn would come here again: in the BIOS
                        // (never recompiled), or with no recompiler at all. Whatever else
                        // a turn looks at ends it.
                        while cpu.swi.is_none()
                            && !bus.halted
                            && bus.cycles < bus.next_event
                            && !bus.irq_due()
                            && (!recompiles || cpu.next < 0x4000)
                        {
                            cpu.step(bus);
                        }
                        if let Some(t) = t {
                            bus.spent[5] += t.elapsed().as_nanos() as u64 * 8;
                        }
                    }
                }
            }
        }
        if check {
            self.check_block();
        }
        let (cpu, bus) = (&mut self.cpu, &mut self.bus);
        if let Some(n) = cpu.swi.take() {
            bios::call(cpu, bus, n);
        }
        if bus.cycles >= bus.next_event {
            bus.sample = bus.sample.wrapping_add(1);
            if bus.timed && bus.sample & 7 == 0 {
                let t = std::time::Instant::now();
                bus.events();
                bus.spent[4] += t.elapsed().as_nanos() as u64 * 8;
            } else {
                bus.events();
            }
        }
    }

    /// A block run for the first time, checked: run by the recompiler, then from the same
    /// moment by the interpreter to the same place, and the two compared (the processor and
    /// the memories). The interpreter's way is kept; a block that came out otherwise is
    /// interpreted from then on, and what differed is written down.
    fn check_block(&mut self) {
        let key = self.cpu.next | self.cpu.thumb() as u32;
        let before = self.save_state();
        // What a saved state leaves out of the processor (a BIOS call waiting, the pipeline).
        let cpu0 = self.cpu.clone();
        // A state put back sets the waits afresh, which would throw every block away.
        let waits_changed = self.bus.waits_changed;
        let Some(jit) = self.jit.as_mut() else { return };
        let (cpu, bus) = (&mut self.cpu, &mut self.bus);
        bus.left_bios();
        let (clocks, waited) = jit.run_once(cpu, bus, false);
        bus.cycles += clocks as u64;
        // (With what its last use of the bus makes the next fetch cost, where it has not
        // counted that itself.)
        let jit_end = bus.cycles + bus.fetch_more(cpu.next, cpu.thumb());
        let (jit_next, jit_thumb) = (cpu.next, cpu.thumb());
        let jit_cpu = (cpu.r, cpu.cpsr, cpu.spsr, cpu.swi);
        let jit_mem = self.memories();
        // The interpreter from the same moment, to the same place at the same time: a
        // block can pass the place it leaves for before it leaves (a loop inside it), so
        // the time it took tells which time round it is.
        let run = |g: &mut Gba, most: Option<usize>| -> Option<usize> {
            g.cpu = cpu0.clone();
            g.apply(&before[5..]);
            g.bus.waits_changed = waits_changed;
            g.cpu.resync(&g.bus);
            g.bus.left_bios();
            let mut best: Option<(u64, usize)> = None;
            for steps in 1..=most.unwrap_or(4096) {
                g.cpu.step(&mut g.bus);
                if most.is_some() {
                    continue;
                }
                if g.cpu.next == jit_next && g.cpu.thumb() == jit_thumb {
                    // (A block has counted already what its last use of the bus makes
                    // the next fetch cost.)
                    let more = g.bus.fetch_more(g.cpu.next, jit_thumb);
                    let off = (g.bus.cycles + more).abs_diff(jit_end);
                    if best.is_none_or(|(b, _)| off < b) {
                        best = Some((off, steps));
                    }
                    if off == 0 {
                        break;
                    }
                }
                if g.cpu.swi.is_some() || g.bus.cycles > jit_end + 64 {
                    break;
                }
            }
            if most.is_none() {
                g.clock_slip = best.map_or(0, |b| b.0);
            }
            most.or(best.map(|b| b.1))
        };
        let found = run(self, None);
        if let Some(steps) = found {
            run(self, Some(steps));
        }
        self.checked.0 += 1;
        if self.clock_slip != 0 {
            self.checked.1 += 1;
            if std::env::var_os("INKBOY_SLIPS").is_some() && self.checked.1 <= 40 {
                eprintln!(
                    "slip {} at {:08X} thumb {} (now {}, recompiled {})",
                    self.clock_slip,
                    key & !1,
                    key & 1,
                    self.bus.cycles,
                    jit_end
                );
            }
        }
        // The interpreter's way is kept: its pipeline is right.
        self.jit_ran = false;
        let mut why = Vec::new();
        if self.cpu.next != jit_next || self.cpu.thumb() != jit_thumb {
            why.push(format!(
                "went to {:08X} (recompiled: {:08X})",
                self.cpu.next, jit_next
            ));
        }
        for i in 0..16 {
            if i != 15 && self.cpu.r[i] != jit_cpu.0[i] {
                why.push(format!(
                    "r{i} {:08X} (recompiled: {:08X})",
                    self.cpu.r[i], jit_cpu.0[i]
                ));
            }
        }
        // The flags and the mode (not the state bit, which `next` says).
        if (self.cpu.cpsr ^ jit_cpu.1) & !0x20 != 0 {
            why.push(format!(
                "cpsr {:08X} (recompiled: {:08X})",
                self.cpu.cpsr, jit_cpu.1
            ));
        }
        if self.cpu.swi != jit_cpu.3 {
            why.push(format!(
                "swi {:?} (recompiled: {:?})",
                self.cpu.swi, jit_cpu.3
            ));
        }
        let mem = self.memories();
        for ((name, a), (_, b)) in mem.iter().zip(jit_mem.iter()) {
            if let Some(i) = a.iter().zip(b.iter()).position(|(x, y)| x != y) {
                why.push(format!(
                    "{name}+{i:X} {:02X} (recompiled: {:02X})",
                    a[i], b[i]
                ));
            }
        }
        let why = (!why.is_empty()).then(|| {
            let thumb = key & 1 != 0;
            let code: Vec<String> = (0..12)
                .map(|n| {
                    let at = (key & !1).wrapping_add(n * if thumb { 2 } else { 4 });
                    if thumb {
                        format!("{:04X}", self.bus.peek16(at))
                    } else {
                        format!("{:08X}", self.bus.peek32(at))
                    }
                })
                .collect();
            format!(
                "{} block at {:08X} [{}]: {}",
                if thumb { "Thumb" } else { "ARM" },
                key & !1,
                code.join(" "),
                why.join("; ")
            )
        });
        let _ = waited;
        if self.check_all && why.is_none() {
            return;
        }
        if let (Some(why), true) = (&why, std::env::var_os("INKBOY_SLIPS").is_some()) {
            eprintln!("slip: {why}");
        }
        if let Some(jit) = self.jit.as_mut() {
            jit.checked(key, why);
        }
    }

    /// The memories a block can change, by name: for comparing (the I/O registers that run
    /// on by themselves left out).
    fn memories(&self) -> Vec<(&'static str, Vec<u8>)> {
        let mut io = self.bus.io.clone();
        // DISPSTAT, VCOUNT, the timers' counts and IF change with time, not code.
        for r in [4usize..8, 0x100..0x110, 0x202..0x204] {
            for i in r {
                if let Some(b) = io.get_mut(i) {
                    *b = 0;
                }
            }
        }
        vec![
            ("ewram", self.bus.ewram.clone()),
            ("iwram", self.bus.iwram.clone()),
            ("vram", self.bus.ppu.vram.clone()),
            ("palette", self.bus.ppu.palette.clone()),
            ("oam", self.bus.ppu.oam.clone()),
            ("io", io),
            ("save", self.bus.save.data.clone()),
        ]
    }

    /// What the recompiler's self-check found, since last asked.
    /// What was counted for the speed shown since last asked (see `Bus::tally`).
    pub fn take_tally(&mut self) -> Tally {
        Tally {
            counts: std::mem::take(&mut self.bus.tally),
            dirtied: std::mem::take(&mut self.bus.dirtied),
            spent_ns: std::mem::take(&mut self.bus.spent),
            code_kb: self
                .jit
                .as_ref()
                .map_or(0, |j| j.used_bytes() as u32 / 1024),
            recompiles: self.jit.is_some(),
        }
    }

    pub fn take_log(&mut self) -> Vec<String> {
        self.jit
            .as_mut()
            .map(|j| std::mem::take(&mut j.log))
            .unwrap_or_default()
    }

    /// The last picture, in the console's colours: 5 bits each of red, green and blue.
    pub fn frame(&self) -> &[u16] {
        &self.bus.ppu.frame
    }

    /// The last picture as greys, 0 black to 255 white, [`W`] by [`H`], darkened as
    /// [`grey_shaded`](Self::grey_shaded) does by 1.6.
    pub fn grey(&self, out: &mut [u8]) {
        self.grey_shaded(out, 1.6);
    }

    /// The last picture as greys, darkened by `gamma`. The Advance's colours are mostly
    /// light (its screen was dim and unlit), so their own brightness looks washed out: they
    /// are darkened as that screen showed them (1 leaves them as they are, more is darker),
    /// the lightest made white and the darkest black, and each goes to the nearest of
    /// [`GREYS`] greys: enough to tell colours of a like brightness apart and to show a
    /// sky's shading, where four left bands. The same for every picture, so the greys hold
    /// still as the picture changes, and the game's own fades show.
    pub fn grey_shaded(&self, out: &mut [u8], gamma: f32) {
        self.grey_in(out, gamma, GREYS, 1);
    }

    /// [`grey_shaded`](Self::grey_shaded) in `greys` greys rather than [`GREYS`] (2 at
    /// least): 4 are the Game Boy's own.
    /// `contrast` says how much of the light and the dark goes to plain white and black:
    /// little (0), as written at [`BLACK`] (1), or much (2).
    pub fn grey_in(&self, out: &mut [u8], gamma: f32, greys: usize, contrast: u8) {
        let table = table(gamma, greys.clamp(2, 16), contrast.min(2));
        for (o, c) in out.iter_mut().zip(&self.bus.ppu.frame) {
            *o = table[(*c & 0x7FFF) as usize];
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
        self.bus.no_code();
        if self.apply(&data[5..]) {
            self.bus.save.dirty = true;
            // The pipeline is not kept in a state: what is in memory there now.
            self.cpu.resync(&self.bus);
            self.jit_ran = false;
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

/// How many greys an Advance picture has, black and white among them. The panel shows a
/// grey as a pattern of black dots, and can tell this many apart at a game dot's size.
pub const GREYS: usize = 8;

/// Brightness (after the darkening) at or under this is black, at or over [`WHITE`] white:
/// a text box's paper and a sky's clouds are white and outlines black, with nothing
/// speckled in them, and the greys between are spread over what is left.
const BLACK: f32 = 0.05;
const WHITE: f32 = 0.85;

/// [`Gba::grey_shaded`]'s grey of each brightness.
fn ramp(gamma: f32, greys: usize, contrast: u8) -> [u8; 256] {
    let mut out = [0u8; 256];
    let top = (greys - 1) as f32;
    let (black, white) = match contrast {
        0 => (0.02, 0.95),
        1 => (BLACK, WHITE),
        _ => (0.12, 0.72),
    };
    for (l, o) in out.iter_mut().enumerate() {
        let v = (l as f32 / 255.0).powf(gamma);
        let step = (((v - black) / (white - black)).clamp(0.0, 1.0) * top).round();
        *o = (step * 255.0 / top).round() as u8;
    }
    out
}

/// The grey of every colour at `gamma` in `greys` greys, worked out once for each asked for.
fn table(gamma: f32, greys: usize, contrast: u8) -> std::sync::Arc<[u8]> {
    type Made = Option<((u32, usize, u8), std::sync::Arc<[u8]>)>;
    static MADE: std::sync::Mutex<Made> = std::sync::Mutex::new(None);
    let key = (gamma.to_bits(), greys, contrast);
    let mut made = MADE.lock().unwrap_or_else(|p| p.into_inner());
    match &*made {
        Some((k, table)) if *k == key => table.clone(),
        _ => {
            let ramp = ramp(gamma, greys, contrast);
            let table: std::sync::Arc<[u8]> =
                (0..0x8000u16).map(|c| ramp[luma(c) as usize]).collect();
            *made = Some((key, table.clone()));
            table
        }
    }
}

pub fn luma(c: u16) -> u8 {
    let (r, g, b) = (
        (c & 31) as u32,
        ((c >> 5) & 31) as u32,
        ((c >> 10) & 31) as u32,
    );
    ((r * 77 + g * 150 + b * 29) * 255 / (31 * 256)) as u8
}

/// The title in a game's header, if the file has one.
pub fn header_title(rom: &[u8]) -> String {
    rom.get(0xA0..0xAC)
        .map(|t| {
            t.iter()
                .take_while(|b| **b != 0)
                .map(|b| *b as char)
                .collect::<String>()
        })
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
    let sum = rom[0xA0..0xBD]
        .iter()
        .fold(0u8, |a, b| a.wrapping_sub(*b))
        .wrapping_sub(0x19);
    sum == rom[0xBD]
}

#[cfg(test)]
mod grey_tests {
    use super::*;

    #[test]
    fn light_colours_are_darkened_the_same_in_every_picture() {
        // Outlines, trees, grass, path, white.
        let at = [40, 106, 181, 220, 250];
        let step = |g: u8| (g as usize * (GREYS - 1) + 127) / 255;
        let light = ramp(1.6, GREYS, 1);
        assert_eq!(at.map(|l| step(light[l])), [0, 2, 5, 6, 7]);
        let dark = ramp(2.2, GREYS, 1);
        assert_eq!(at.map(|l| step(dark[l])), [0, 1, 4, 6, 7]);
    }

    #[test]
    fn there_are_eight_greys_from_black_to_white() {
        let ramp = ramp(1.6, GREYS, 1);
        let mut seen: Vec<u8> = ramp.to_vec();
        seen.dedup();
        assert_eq!(seen.len(), GREYS);
        assert_eq!((ramp[0], ramp[255]), (0, 255));
        assert!(ramp.windows(2).all(|w| w[0] <= w[1]));
        // Paper that is not quite white is white, ink that is not quite black is black.
        assert_eq!((ramp[245], ramp[30]), (255, 0));
        // Four are the Game Boy's.
        let mut four = super::ramp(1.6, 4, 1).to_vec();
        four.dedup();
        assert_eq!(four, [0, 85, 170, 255]);
    }
}
