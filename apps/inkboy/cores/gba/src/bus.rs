//! Everything the processor reaches through the bus: memory, the I/O registers, the timers,
//! DMA, interrupts, the cartridge and its save, and the clock that drives the screen.

use crate::ppu::Ppu;
use crate::rtc::Rtc;
use crate::save::Save;
use crate::snap::Snap;

/// Clocks in a line of the screen, and before its horizontal blank.
pub const LINE: u64 = 1232;
/// (The H-blank flag, its interrupt and its DMA come 1006 clocks into a line, 46 after
/// the last dot is drawn.)
pub const HDRAW: u64 = 1006;
pub const LINES: u32 = 228;
pub const VISIBLE: u32 = 160;

pub const IRQ_VBLANK: u16 = 1 << 0;
pub const IRQ_HBLANK: u16 = 1 << 1;
pub const IRQ_VCOUNT: u16 = 1 << 2;
pub const IRQ_TIMER0: u16 = 1 << 3;
pub const IRQ_SERIAL: u16 = 1 << 7;
pub const IRQ_DMA0: u16 = 1 << 8;
pub const IRQ_KEYPAD: u16 = 1 << 12;

/// The BIOS this core uses in place of Nintendo's: only what a game can see run, the
/// interrupt handler, as the real one has it. Software interrupts are stood in for.
const BIOS: &[u32] = &[
    0xE3A0_F302, // 0x00 reset: mov pc, #0x08000000
    0xEAFF_FFFE, // 0x04 undefined: b .
    0xE1B0_F00E, // 0x08 swi: movs pc, lr
    0xE25E_F004, // 0x0C prefetch abort: subs pc, lr, #4
    0xE25E_F008, // 0x10 data abort: subs pc, lr, #8
    0xEAFF_FFFE, // 0x14
    0xEA00_0042, // 0x18 irq: b 0x128
    0xE25E_F004, // 0x1C fiq: subs pc, lr, #4
];
const BIOS_IRQ: &[u32] = &[
    0xE92D_500F, // 0x128 stmfd sp!, {r0-r3, r12, lr}
    0xE3A0_0301, // mov r0, #0x04000000
    0xE28F_E000, // add lr, pc, #0
    0xE510_F004, // ldr pc, [r0, #-4]
    0xE8BD_500F, // ldmfd sp!, {r0-r3, r12, lr}
    0xE25E_F004, // subs pc, lr, #4
    // Never run: what a read of the BIOS gives after an interrupt, as on the console.
    0xE1A0_0000,
    0xE55E_C002,
];

#[derive(Clone, Copy, Default)]
struct Timer {
    reload: u16,
    ctrl: u16,
    /// The count at clock `since`.
    count: u16,
    since: u64,
    /// When it next overflows, if it counts on its own.
    at: u64,
}

const PRESCALE: [u32; 4] = [0, 6, 8, 10];

#[derive(Clone, Copy, Default)]
struct Dma {
    src: u32,
    dst: u32,
    count: u32,
    ctrl: u16,
}

/// The clocks from an interrupt being asked for to its reaching the processor, which
/// takes it before its next instruction (mGBA's suite measures both).
const IRQ_DELAY: u64 = 3;
/// (A transfer of the serial port starts a little after it is asked for: by mGBA's suite.)
const SIO_DELAY: u64 = 11;

/// The clocks from the write that starts a DMA to its taking the bus.
const DMA_DELAY: u64 = 2;

/// The most the prefetch buffer gets ahead by, in clocks, whatever the cartridge's speed.
const CREDIT_MOST: u32 = 72;

// Laid out as written, with what recompiled code reaches by a small offset from the
// bus's address first: an offset past 4095 does not fit in an instruction.
#[repr(C)]
pub struct Bus {
    /// Clocks since power on.
    pub cycles: u64,
    /// When something next happens: [`Bus::events`] is due.
    pub next_event: u64,
    /// Recompiled code's clocks not yet added to `cycles` (they are when its block ends):
    /// handed to the bus around a slow access so that the access happens at its time.
    pub pending: u32,
    /// The clocks recompiled code had counted when it came to the block it is in.
    pub before: u32,
    /// Something that the recompiled code must stop for happened: an I/O register written
    /// (it may raise an interrupt, halt, start a DMA), or code written over.
    pub stop: bool,
    /// Clocks the prefetch buffer is ahead by: it reads the cartridge on while the
    /// processor is busy elsewhere (an access to other memory, the multiplier), and the
    /// fetches after take that much less, down to a clock each. At most eight halfwords.
    pub credit: u32,
    /// The same as recompiled code keeps it (less the most its block's code can use),
    /// handed over around a slow access.
    pub credit_x: i32,
    /// A slow load ran past what its block allowed for: where its stub goes back to, to
    /// leave the block after its instruction (see `jit::at_site`). Nothing otherwise.
    pub alt: u32,
    /// The clocks the rest of a block may take after the instruction the interpreter is
    /// called for (`jit::NO_REST`: no matter).
    pub rest: u32,
    /// An access that is not its instruction's last ran past what its block allowed for.
    pub over: bool,
    /// When the next thing happens that the game can see to the clock (an interrupt it
    /// has let in, a DMA at the blank): recompiled code, which is run a block at a time,
    /// stops short of it and the interpreter goes up to it, one instruction at a time.
    pub exact_at: u64,
    /// `exact_at` kept near the clock (recompiled code compares the bottom halves): a
    /// block only runs on into another that is over by then.
    pub near_at: u64,
    /// The clock (its bottom half) past which recompiled blocks do not run on into one
    /// another: the one before the next event, or long past once `stop` is asked for.
    /// One compare for the two, set by [`Bus::relink`].
    pub link_at: u32,
    /// The longest block's clocks: the dispatcher need not look a block's own up while
    /// nothing is nearer than that.
    pub slack: u32,
    /// An I/O register was written: `exact_at` is to be worked out again.
    pub exact_stale: bool,
    /// Where the processor's next fetch is (the instruction after next: r15), and whether
    /// it runs Thumb code: what a read of nothing gives ("open bus") is the code there.
    pub prefetch: u32,
    pub prefetch_thumb: bool,
    /// The bus was used for data (or the pipeline is refilled): the processor's next
    /// fetch is not sequential, and costs a nonsequential access.
    pub nonseq: bool,
    /// The cartridge was read as data: the prefetch buffer began again, and the next
    /// fetch is a nonsequential one whatever the buffer.
    pub cut: bool,
    /// Where a word read or written next would follow the last one (odd: nowhere).
    pub run: u32,
    /// When the DMA channels a write started take the bus (see `dma_now`).
    pub dma_at: u64,
    /// Counted for the speed shown, since last asked: instructions the interpreter ran
    /// between blocks, blocks the dispatcher called, the slow ways through the bus from
    /// blocks, instructions blocks gave the interpreter, blocks made; then the slow ways
    /// again by kind: the cartridge, the registers, video memory, the rest; and the
    /// blocks made inside another block.
    pub tally: [u32; 10],
    /// And the pages of code written to; then where the time went (ns): in blocks (one
    /// call in sixteen timed, and counted sixteen times), in the slow ways through the
    /// bus from them (the same; part of the first), drawing lines, in a picture's whole
    /// run, in the events (one in eight timed) and in the interpreter between blocks
    /// (one turn in eight).
    pub dirtied: u32,
    pub spent: [u64; 8],
    pub sample: u32,

    pub bios: Vec<u8>,
    pub ewram: Vec<u8>,
    pub iwram: Vec<u8>,
    pub io: Vec<u8>,
    pub ppu: Ppu,
    pub rom: Vec<u8>,
    pub save: Save,
    /// The cartridge clock, on the cartridge's pins.
    pub rtc: Rtc,

    /// The start of the current line.
    line_start: u64,
    in_hblank: bool,
    pub vcount: u32,
    /// A picture finished (the vertical blank began) since this was last cleared.
    pub frame_done: bool,
    /// Draw the lines of the picture (else only run).
    pub draw: bool,
    /// Where the instruction being interpreted began (what it reads of the line has
    /// happened by then).
    pub step_at: u64,

    pub halted: bool,
    /// In the BIOS's wait for an interrupt: it has forgotten the old ones already.
    pub waiting: bool,
    /// A Halt call is under way: made again once woken, it is over (see `bios::halt`).
    pub halt_back: bool,
    /// An interrupt is asked for and enabled: the processor takes it.
    pub irq_line: bool,
    /// When an interrupt asked for reaches the processor (and wakes it): seven clocks
    /// after it is asked for, as mGBA measured.
    pub irq_at: u64,
    timers: [Timer; 4],
    dma: [Dma; 4],
    /// The last value DMA carried: what it writes when it reads from where it cannot.
    dma_latch: u32,
    /// Where the processor was (its r15) when a DMA last ran: see `open_bus`.
    dma_r15: u32,
    /// When the serial port's transfer is over (it is sending by its own clock).
    sio_at: u64,
    fifo: [u8; 2],
    /// Buttons held (bits of KEYINPUT, set when held).
    pub keys: u16,
    bios_latch: u32,
    in_bios: bool,
    /// The pipeline is refilled (after a jump): the next fetch is nonsequential.
    pub refill: bool,
    /// WAITCNT's prefetch buffer is on.
    prefetch_on: bool,
    /// The DMA channels a write started (a bit each).
    dma_now: u8,
    /// Pages of 256 bytes of work memory (external then internal) that recompiled code was
    /// made from: a write to one marks it in `dirty`, and its code goes.
    pub code_pages: Vec<bool>,
    /// Of each page, which of its 64 words code was made from: a write to another (data
    /// kept next to code) is nothing to the code.
    pub code_units: Vec<u64>,
    pub dirty: Vec<u16>,
    /// WAITCNT changed what memory costs: recompiled code counted the old clocks.
    pub waits_changed: bool,
    /// Fast mode (see `Gba::set_fast`), and the game's wait loop it skips (0: none).
    pub fast: bool,
    pub idle_loop: u32,
    /// Memory with no wait states (see `Gba::set_no_waits`).
    pub no_waits: bool,
    /// Clocks per access by region (address bits 24 to 27): 16-bit, 32-bit, sequential.
    n16: [u8; 16],
    n32: [u8; 16],
    s16: [u8; 16],
    s32: [u8; 16],
    /// How far past its first 256 bytes (where a clock's pins may answer) the cartridge
    /// goes on, less a word: code fetched from there is read straight from it.
    rom_plain: usize,
    /// Where the time goes is measured (`spent`): only while someone reads it, as reading
    /// the clock is dear on the reader.
    pub timed: bool,
}

impl Bus {
    pub fn new(rom: Vec<u8>, save: Save) -> Bus {
        let mut bios = vec![0u8; 0x4000];
        for (i, w) in BIOS.iter().enumerate() {
            bios[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        for (i, w) in BIOS_IRQ.iter().enumerate() {
            bios[0x128 + i * 4..0x128 + i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        let rom_plain = rom.len().min(0x0200_0000).saturating_sub(0x103);
        let mut b = Bus {
            rom_plain,
            timed: false,
            bios,
            ewram: vec![0; 0x40000],
            iwram: vec![0; 0x8000],
            io: vec![0; 0x400],
            ppu: Ppu::new(),
            rom,
            save,
            rtc: Rtc::new(),
            cycles: 0,
            next_event: HDRAW,
            line_start: 0,
            in_hblank: false,
            vcount: 0,
            frame_done: false,
            draw: true,
            step_at: 0,
            halted: false,
            waiting: false,
            halt_back: false,
            irq_line: false,
            irq_at: u64::MAX,
            timers: [Timer::default(); 4],
            dma: [Dma::default(); 4],
            dma_latch: 0,
            dma_r15: 0,
            sio_at: u64::MAX,
            fifo: [0; 2],
            keys: 0,
            bios_latch: 0xE129_F000,
            in_bios: false,
            prefetch: 0x0800_0008,
            prefetch_thumb: false,
            nonseq: false,
            refill: false,
            prefetch_on: false,
            credit: 0,
            credit_x: 0,
            alt: 0,
            rest: 0xFFFF,
            over: false,
            exact_at: u64::MAX,
            near_at: 1 << 30,
            link_at: 0,
            slack: 0,
            tally: [0; 10],
            dirtied: 0,
            spent: [0; 8],
            sample: 0,
            exact_stale: true,
            cut: false,
            run: 1,
            dma_now: 0,
            dma_at: u64::MAX,
            pending: 0,
            before: 0,
            code_pages: vec![false; CODE_PAGES],
            code_units: vec![0; CODE_PAGES],
            dirty: Vec::new(),
            waits_changed: false,
            fast: false,
            idle_loop: 0,
            no_waits: false,
            stop: false,
            n16: [1; 16],
            n32: [1; 16],
            s16: [1; 16],
            s32: [1; 16],
        };
        b.set_waits(0);
        b.io[0x88] = 0x00; // SOUNDBIAS
        b.io[0x89] = 0x02;
        b.io[0x300] = 1; // POSTFLG: past the BIOS's start-up
                         // The affine backgrounds at one to one, as the BIOS leaves them.
        for at in [0x20, 0x26, 0x30, 0x36] {
            b.io[at + 1] = 1;
        }
        b
    }

    /// The clocks of each memory region from WAITCNT.
    pub fn set_no_waits(&mut self, on: bool) {
        if self.no_waits != on {
            self.no_waits = on;
            self.set_waits(self.reg16(0x204));
        }
    }

    fn set_waits(&mut self, w: u16) {
        const N: [u8; 4] = [4, 3, 2, 8];
        let on = w & (1 << 14) != 0;
        self.waits_changed |= self.prefetch_on != on;
        self.prefetch_on = on;
        let w = w as usize;
        for r in 0..16 {
            let (n16, s16, n32, s32) = match r {
                0 => (1, 1, 1, 1),
                2 => (3, 3, 6, 6),
                3 | 4 | 7 => (1, 1, 1, 1),
                5 | 6 => (1, 1, 2, 2),
                8..=13 => {
                    let ws = (r - 8) / 2;
                    let n = N[(w >> (2 + ws * 3)) & 3] + 1;
                    let s = match (ws, (w >> (4 + ws * 3)) & 1) {
                        (0, 0) => 3,
                        (0, _) => 2,
                        (1, 0) => 5,
                        (1, _) => 2,
                        (_, 0) => 9,
                        _ => 2,
                    };
                    (n, s, n + s, s * 2)
                }
                14 | 15 => {
                    let n = N[w & 3] + 1;
                    (n, n, n, n)
                }
                _ => (1, 1, 1, 1),
            };
            // (Halfwords at a time: a word is two.)
            let (n16, s16, n32, s32) = if self.no_waits && matches!(r, 2 | 8..=13) {
                (1, 1, 2, 2)
            } else {
                (n16, s16, n32, s32)
            };
            self.waits_changed |=
                (self.n16[r], self.s16[r], self.n32[r], self.s32[r]) != (n16, s16, n32, s32);
            self.n16[r] = n16;
            self.s16[r] = s16;
            self.n32[r] = n32;
            self.s32[r] = s32;
        }
    }

    /// The clocks to fetch an instruction at `addr`, as code runs: for the recompiler.
    pub fn code_cost(&self, addr: u32, thumb: bool) -> u32 {
        let r = ((addr >> 24) & 15) as usize;
        if thumb {
            self.s16[r] as u32
        } else {
            self.s32[r] as u32
        }
    }

    /// What a fetch at `addr` costs more (or less) after the bus carried data, or the
    /// multiplier ran: for the recompiler too.
    pub fn nonseq_cost(&self, addr: u32, thumb: bool) -> u32 {
        if self.buffer_most(addr) != 0 {
            0
        } else {
            self.nonseq_more(addr, thumb)
        }
    }

    /// The most clocks the prefetch buffer can be ahead by for code at `addr` (eight
    /// halfwords' reading), or nothing if code there does not come through it.
    pub fn buffer_most(&self, addr: u32) -> u32 {
        let r = ((addr >> 24) & 15) as usize;
        if self.prefetch_on && (8..=0xD).contains(&r) {
            8 * self.s16[r] as u32
        } else {
            0
        }
    }

    /// How many clocks more a nonsequential fetch at `addr` takes than a sequential one.
    /// The clocks of a sequential halfword at `addr`.
    pub fn seq16(&self, addr: u32) -> u32 {
        self.s16[((addr >> 24) & 15) as usize] as u32
    }

    /// The clocks of a nonsequential read of data at `addr` (a word, or less).
    pub fn data_cost(&self, addr: u32, word: bool) -> u32 {
        let r = ((addr >> 24) & 15) as usize;
        (if word { self.n32[r] } else { self.n16[r] }) as u32
    }

    pub fn nonseq_more(&self, addr: u32, thumb: bool) -> u32 {
        let r = ((addr >> 24) & 15) as usize;
        if thumb {
            (self.n16[r] - self.s16[r]) as u32
        } else {
            (self.n32[r] - self.s32[r]) as u32
        }
    }

    /// Recompiled code counts each fetch as a sequential one through the prefetch buffer:
    /// what the bus was last used for (the cartridge read as data, or anything where the
    /// buffer is not) makes the next one, at `addr`, cost this much more.
    pub fn fetch_more(&self, addr: u32, thumb: bool) -> u64 {
        let late = if self.buffer_most(addr) != 0 {
            self.cut
        } else {
            self.nonseq || self.cut
        };
        if late {
            self.nonseq_more(addr, thumb) as u64
        } else {
            0
        }
    }

    /// [`fetch_more`](Self::fetch_more) counted, and forgotten.
    pub fn settle_fetch(&mut self, addr: u32, thumb: bool) {
        self.cycles += self.fetch_more(addr, thumb);
        if self.cut && self.buffer_most(addr) != 0 {
            self.credit = 0;
        }
        self.cut = false;
        self.nonseq = false;
        self.run = 1;
    }

    /// A DMA a write started has yet to take the bus.
    pub fn dma_coming(&self) -> bool {
        self.dma_at != u64::MAX
    }

    pub fn refill_cost(&self, addr: u32, thumb: bool) -> u32 {
        let r = ((addr >> 24) & 15) as usize;
        if thumb {
            (self.n16[r] + self.s16[r]) as u32
        } else {
            (self.n32[r] + self.s32[r]) as u32
        }
    }

    /// The clocks a word read from `addr` takes: for the recompiler.
    pub fn read_cost16(&self, addr: u32) -> u32 {
        self.n16[((addr >> 24) & 15) as usize] as u32
    }

    /// Where the work memories are: for the recompiler's quick accesses.
    pub fn ewram_ptr(&self) -> *const u8 {
        self.ewram.as_ptr()
    }

    pub fn iwram_ptr(&self) -> *const u8 {
        self.iwram.as_ptr()
    }

    pub fn read_cost32(&self, addr: u32) -> u32 {
        self.n32[((addr >> 24) & 15) as usize] as u32
    }

    /// Code, read without a clock or anything else happening: for the recompiler.
    pub fn peek32(&self, addr: u32) -> u32 {
        let a = addr & !3;
        let w = |m: &[u8], i: usize| {
            m.get(i..i + 4)
                .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
        };
        match a >> 24 {
            2 => w(&self.ewram, (a & 0x3FFFF) as usize),
            3 => w(&self.iwram, (a & 0x7FFF) as usize),
            8..=0xD => w(&self.rom, (a & 0x01FF_FFFF) as usize),
            _ => 0,
        }
    }

    pub fn peek16(&self, addr: u32) -> u16 {
        (self.peek32(addr) >> ((addr & 2) * 8)) as u16
    }

    /// A halfword of memory as the processor fetches code from it, without a clock or
    /// anything else happening: what open bus shows.
    fn code16(&self, addr: u32) -> u16 {
        let h = |m: &[u8], i: usize| {
            m.get(i..i + 2)
                .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
        };
        let a = addr & !1;
        match a >> 24 {
            0 => h(&self.bios, (a & 0x3FFE) as usize),
            2 => h(&self.ewram, (a & 0x3FFFE) as usize),
            3 => h(&self.iwram, (a & 0x7FFE) as usize),
            5 => h(&self.ppu.palette, (a & 0x3FE) as usize),
            6 => h(&self.ppu.vram, vram_index(a)),
            7 => h(&self.ppu.oam, (a & 0x3FE) as usize),
            8..=0xD => {
                let i = (a & 0x01FF_FFFE) as usize;
                self.rom
                    .get(i..i + 2)
                    .map_or((a >> 1) as u16, |b| u16::from_le_bytes([b[0], b[1]]))
            }
            _ => 0,
        }
    }

    /// What a read of nothing gives, as a word: the code the processor last fetched.
    /// In ARM code the word at r15; in Thumb code the halfword at r15 twice, but from the
    /// BIOS, OAM and internal work memory, which are 32 bits wide, with its neighbour.
    pub fn open_bus(&self) -> u32 {
        let p = self.prefetch;
        // The instruction right after a DMA finds what the DMA last carried still there.
        if p.wrapping_sub(self.dma_r15) == if self.prefetch_thumb { 2 } else { 4 } {
            return self.dma_latch;
        }
        if !self.prefetch_thumb {
            return self.code16(p & !3) as u32 | (self.code16((p & !3) + 2) as u32) << 16;
        }
        let at = self.code16(p) as u32;
        let aligned = p & 2 == 0;
        match p >> 24 {
            0 | 7 if aligned => at | (self.code16(p + 2) as u32) << 16,
            3 if aligned => at | (self.code16(p - 2) as u32) << 16,
            0 | 7 | 3 => self.code16(p - 2) as u32 | at << 16,
            _ => at * 0x0001_0001,
        }
    }

    /// A word of the cartridge, which never changes; none elsewhere (or past its end).
    pub fn peek_rom32(&self, addr: u32) -> Option<u32> {
        let a = (addr & 0x01FF_FFFC) as usize;
        if !(0x0800_0000..0x0E00_0000).contains(&addr) || self.save.eeprom_at(addr, self.rom.len())
        {
            return None;
        }
        self.rom
            .get(a..a + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }

    /// Code runs from outside the BIOS now (a recompiled block): reading it gives what it
    /// last ran.
    pub fn left_bios(&mut self) {
        self.in_bios = false;
    }

    /// After a BIOS call: what the real BIOS's way out leaves to be read.
    pub fn after_swi(&mut self) {
        self.bios_latch = 0xE3A0_2004;
        // Its way back refilled the pipeline, counted with the call.
        self.credit = 0;
        self.cut = false;
        self.nonseq = false;
    }

    /// A write to work memory at `addr` that changes what is there (`changes` says, asked
    /// only when code was made from that word): recompiled code made from there is old
    /// now. Writing what is there already, as a game that copies its code into work
    /// memory again and again does, is nothing.
    #[inline]
    fn touch(&mut self, addr: u32, changes: impl FnOnce(&Bus) -> bool) {
        if let Some(p) = code_page(addr) {
            if self.code_pages[p]
                && self.code_units[p] >> ((addr & 0xFF) >> 2) & 1 != 0
                && changes(self)
            {
                self.code_pages[p] = false;
                self.stop = true;
                self.dirty.push(p as u16);
            }
        }
    }

    /// No code is made from work memory any more.
    pub fn no_code(&mut self) {
        self.code_pages.fill(false);
        self.code_units.fill(0);
        self.dirty.clear();
    }

    /// Code was made from `start` up to `end`, in work memory.
    pub fn code_from(&mut self, start: u32, end: u32) {
        let mut a = start & !3;
        while a < end {
            if let Some(p) = code_page(a) {
                self.code_pages[p] = true;
                self.code_units[p] |= 1 << ((a & 0xFF) >> 2);
            }
            a = a.wrapping_add(4);
        }
    }

    #[inline]
    pub fn idle(&mut self, n: u64) {
        self.cycles += n;
        self.credit = (self.credit + n as u32).min(CREDIT_MOST);
    }

    /// The bus carries data at `addr`, a word of it or less: its clocks.
    #[inline]
    fn data(&mut self, addr: u32, word: bool) {
        let r = ((addr >> 24) & 15) as usize;
        self.nonseq = true;
        if self.dma_at <= self.cycles {
            self.dma_due();
        }
        if (8..=0xD).contains(&r) {
            self.stop_prefetch();
            // A word after the last, with no fetch between (a block transfer's second
            // and later): a sequential read.
            self.cycles += match (word, self.run == addr) {
                (true, true) => self.s32[r],
                (true, false) => self.n32[r],
                _ => self.n16[r],
            } as u64;
            self.run = if word { addr.wrapping_add(4) } else { 1 };
        } else {
            let n = if word { self.n32[r] } else { self.n16[r] };
            self.cycles += n as u64;
            self.credit = (self.credit + n as u32).min(CREDIT_MOST);
        }
    }

    /// The cartridge is wanted for something else than the code read ahead: the prefetch
    /// buffer is stopped and emptied. Stopped a clock before the end of a halfword, it
    /// takes that clock first.
    #[inline]
    fn stop_prefetch(&mut self) {
        if self.prefetch_on && (0x0800_0000..0x0E00_0000).contains(&self.prefetch) {
            let s = self.s16[((self.prefetch >> 24) & 15) as usize] as u32;
            if self.credit < 8 * s {
                // (What is left of the credit over whole halfwords: no division, which
                // the reader's processor has none for.)
                let mut left = self.credit;
                while left >= s {
                    left -= s;
                }
                if left == s - 1 {
                    self.cycles += 1;
                }
            }
        }
        self.credit = 0;
        self.cut = true;
    }

    /// The clocks of a fetch after the last one, `s` clocks from the cartridge itself
    /// (`n` when it must begin again).
    #[inline]
    fn fetch_cost(&mut self, r: usize, s: u8, n: u8) -> u64 {
        self.run = 1;
        if self.refill {
            self.credit = 0;
            self.cut = false;
            return n as u64;
        }
        if self.prefetch_on && (8..=0xD).contains(&r) {
            if self.cut {
                self.cut = false;
                self.credit = 0;
                return n as u64;
            }
            let credit = self.credit.min(8 * self.s16[r] as u32);
            let saved = credit.min(s as u32 - 1);
            self.credit = credit - saved;
            return (s as u32 - saved) as u64;
        }
        self.cut = false;
        if self.nonseq {
            n as u64
        } else {
            s as u64
        }
    }

    // The processor's view.

    #[inline]
    pub fn fetch32(&mut self, addr: u32) -> u32 {
        let r = ((addr >> 24) & 15) as usize;
        self.cycles += self.fetch_cost(r, self.s32[r], self.n32[r]);
        self.nonseq = false;
        self.refill = false;
        if r == 0 {
            self.in_bios = true;
            // Outside the BIOS, reading it gives what the pipeline last took from it.
            self.bios_latch = self.read_bios32(addr);
            return self.bios_latch;
        }
        self.in_bios = false;
        let off = (addr & !3).wrapping_sub(0x0800_0100) as usize;
        if off < self.rom_plain {
            let a = off + 0x100;
            return u32::from_le_bytes(self.rom[a..a + 4].try_into().unwrap());
        }
        self.load32(addr)
    }

    #[inline]
    pub fn fetch16(&mut self, addr: u32) -> u16 {
        let r = ((addr >> 24) & 15) as usize;
        self.cycles += self.fetch_cost(r, self.s16[r], self.n16[r]);
        self.nonseq = false;
        self.refill = false;
        if r == 0 {
            self.in_bios = true;
            self.bios_latch = self.read_bios32(addr & !3);
            let v = self.read_bios32(addr & !3);
            return (v >> ((addr & 2) * 8)) as u16;
        }
        self.in_bios = false;
        // Mostly the cartridge's own bytes (its first two regions, never the save's).
        let off = (addr & !1).wrapping_sub(0x0800_0100) as usize;
        if off < self.rom_plain {
            let a = off + 0x100;
            return u16::from_le_bytes([self.rom[a], self.rom[a + 1]]);
        }
        self.load16(addr)
    }

    pub fn read8(&mut self, addr: u32) -> u8 {
        self.data(addr, false);
        self.load8(addr)
    }

    pub fn read16(&mut self, addr: u32) -> u16 {
        self.data(addr, false);
        self.load16(addr)
    }

    pub fn read32(&mut self, addr: u32) -> u32 {
        self.data(addr, true);
        self.load32(addr)
    }

    pub fn write8(&mut self, addr: u32, v: u8) {
        self.data(addr, false);
        self.store8(addr, v);
    }

    pub fn write16(&mut self, addr: u32, v: u16) {
        self.data(addr, false);
        self.store16(addr, v);
    }

    pub fn write32(&mut self, addr: u32, v: u32) {
        self.data(addr, true);
        self.store32(addr, v);
    }

    /// A word of the BIOS as a read sees it: only code running in it may read it, else
    /// what it last fetched from it; past its end, nothing (open bus).
    fn bios_word(&self, addr: u32) -> u32 {
        if addr >= 0x4000 {
            self.open_bus()
        } else if self.in_bios {
            self.read_bios32(addr & !3)
        } else {
            self.bios_latch
        }
    }

    fn read_bios32(&self, addr: u32) -> u32 {
        if addr >= 0x4000 {
            return 0;
        }
        let a = (addr & 0x3FFC) as usize;
        u32::from_le_bytes(self.bios[a..a + 4].try_into().unwrap())
    }

    // Memory without clocks.

    pub fn load8(&mut self, addr: u32) -> u8 {
        match addr >> 24 {
            0 => {
                let w = self.bios_word(addr);
                (w >> ((addr & 3) * 8)) as u8
            }
            2 => self.ewram[(addr & 0x3FFFF) as usize],
            3 => self.iwram[(addr & 0x7FFF) as usize],
            4 => self.io_read8(addr),
            5 => self.ppu.palette[(addr & 0x3FF) as usize],
            6 => self.ppu.vram[vram_index(addr)],
            7 => self.ppu.oam[(addr & 0x3FF) as usize],
            8..=0xD => {
                if self.save.eeprom_at(addr, self.rom.len()) {
                    return self.save.eeprom_read() as u8;
                }
                if addr >> 24 == 8 && self.rtc.covers(addr & 0x01FF_FFFF) {
                    return (self.rtc.read(addr & 0xFF) >> ((addr & 1) * 8)) as u8;
                }
                let a = (addr & 0x01FF_FFFF) as usize;
                match self.rom.get(a) {
                    Some(b) => *b,
                    None => ((addr >> 1) >> ((addr & 1) * 8)) as u8,
                }
            }
            0xE | 0xF => self.save.read8(addr & 0xFFFF),
            _ => (self.open_bus() >> ((addr & 3) * 8)) as u8,
        }
    }

    pub fn load16(&mut self, raw: u32) -> u16 {
        let addr = raw & !1;
        match addr >> 24 {
            0 => {
                let w = self.bios_word(addr);
                (w >> ((addr & 2) * 8)) as u16
            }
            2 => {
                let a = (addr & 0x3FFFE) as usize;
                u16::from_le_bytes([self.ewram[a], self.ewram[a + 1]])
            }
            3 => {
                let a = (addr & 0x7FFE) as usize;
                u16::from_le_bytes([self.iwram[a], self.iwram[a + 1]])
            }
            4 => self.io_read16(addr),
            5 => {
                let a = (addr & 0x3FE) as usize;
                u16::from_le_bytes([self.ppu.palette[a], self.ppu.palette[a + 1]])
            }
            6 => {
                let a = vram_index(addr);
                u16::from_le_bytes([self.ppu.vram[a], self.ppu.vram[a + 1]])
            }
            7 => {
                let a = (addr & 0x3FE) as usize;
                u16::from_le_bytes([self.ppu.oam[a], self.ppu.oam[a + 1]])
            }
            8..=0xD => {
                if self.save.eeprom_at(addr, self.rom.len()) {
                    return self.save.eeprom_read();
                }
                if addr >> 24 == 8 && self.rtc.covers(addr & 0x01FF_FFFF) {
                    return self.rtc.read(addr & 0xFF);
                }
                let a = (addr & 0x01FF_FFFE) as usize;
                match self.rom.get(a..a + 2) {
                    Some(b) => u16::from_le_bytes([b[0], b[1]]),
                    None => (addr >> 1) as u16,
                }
            }
            0xE | 0xF => self.save.read8(raw & 0xFFFF) as u16 * 0x0101,
            _ => (self.open_bus() >> ((addr & 2) * 8)) as u16,
        }
    }

    pub fn load32(&mut self, raw: u32) -> u32 {
        let addr = raw & !3;
        match addr >> 24 {
            0 => self.bios_word(addr),
            1 => self.open_bus(),
            2 => {
                let a = (addr & 0x3FFFC) as usize;
                u32::from_le_bytes(self.ewram[a..a + 4].try_into().unwrap())
            }
            3 => {
                let a = (addr & 0x7FFC) as usize;
                u32::from_le_bytes(self.iwram[a..a + 4].try_into().unwrap())
            }
            8..=0xC => {
                if addr >> 24 == 8 && self.rtc.covers(addr & 0x01FF_FFFF) {
                    return self.rtc.read(addr & 0xFF) as u32
                        | (self.rtc.read((addr & 0xFF) + 2) as u32) << 16;
                }
                let a = (addr & 0x01FF_FFFC) as usize;
                match self.rom.get(a..a + 4) {
                    Some(b) => u32::from_le_bytes(b.try_into().unwrap()),
                    None => ((addr >> 1) & 0xFFFF) | (((addr + 2) >> 1) << 16),
                }
            }
            0xE | 0xF => self.save.read8(raw & 0xFFFF) as u32 * 0x0101_0101,
            _ => self.load16(addr) as u32 | (self.load16(addr + 2) as u32) << 16,
        }
    }

    pub fn store8(&mut self, addr: u32, v: u8) {
        self.touch(addr, |b| {
            (b.peek16(addr & !1) >> ((addr & 1) * 8)) as u8 != v
        });
        match addr >> 24 {
            2 => self.ewram[(addr & 0x3FFFF) as usize] = v,
            3 => self.iwram[(addr & 0x7FFF) as usize] = v,
            4 => self.io_write8(addr, v),
            5 => self.store16(addr & !1, v as u16 * 0x0101),
            6 => {
                // A byte to the backgrounds goes to both halves; to the objects, nowhere.
                let a = vram_index(addr);
                let bitmap = self.io[0] & 7 >= 3;
                if a < if bitmap { 0x14000 } else { 0x10000 } {
                    if self.ppu.vram[a & !1] != v || self.ppu.vram[a | 1] != v {
                        self.ppu.vram[a & !1] = v;
                        self.ppu.vram[a | 1] = v;
                        self.ppu.vram_changed(a);
                    }
                }
            }
            0xE | 0xF => self.save.write8(addr & 0xFFFF, v),
            _ => {}
        }
    }

    pub fn store16(&mut self, raw: u32, v: u16) {
        let addr = raw & !1;
        self.touch(addr, |b| b.peek16(addr) != v);
        let [lo, hi] = v.to_le_bytes();
        match addr >> 24 {
            2 => {
                let a = (addr & 0x3FFFE) as usize;
                self.ewram[a] = lo;
                self.ewram[a + 1] = hi;
            }
            3 => {
                let a = (addr & 0x7FFE) as usize;
                self.iwram[a] = lo;
                self.iwram[a + 1] = hi;
            }
            4 => {
                self.io_write8(addr, lo);
                self.io_write8(addr + 1, hi);
            }
            5 => {
                self.ppu.set_colour((addr & 0x3FE) as usize, v);
            }
            6 => {
                let a = vram_index(addr);
                if self.ppu.vram[a] != lo || self.ppu.vram[a + 1] != hi {
                    self.ppu.vram[a] = lo;
                    self.ppu.vram[a + 1] = hi;
                    self.ppu.vram_changed(a);
                }
            }
            7 => {
                let a = (addr & 0x3FE) as usize;
                if self.ppu.oam[a] != lo || self.ppu.oam[a + 1] != hi {
                    self.ppu.oam[a] = lo;
                    self.ppu.oam[a + 1] = hi;
                    self.ppu.oam_changed();
                }
            }
            8..=0xD => {
                if self.save.eeprom_at(addr, self.rom.len()) {
                    self.save.eeprom_write(v);
                } else if addr & 0xFFFF_FF00 == 0x0800_0000 {
                    self.rtc.write(addr & 0xFF, v);
                }
            }
            0xE | 0xF => self.save.write8(raw & 0xFFFF, (v >> ((raw & 1) * 8)) as u8),
            _ => {}
        }
    }

    pub fn store32(&mut self, raw: u32, v: u32) {
        let addr = raw & !3;
        self.touch(addr, |b| b.peek32(addr) != v);
        match addr >> 24 {
            2 => {
                let a = (addr & 0x3FFFC) as usize;
                self.ewram[a..a + 4].copy_from_slice(&v.to_le_bytes());
            }
            3 => {
                let a = (addr & 0x7FFC) as usize;
                self.iwram[a..a + 4].copy_from_slice(&v.to_le_bytes());
            }
            0xE | 0xF => self.save.write8(raw & 0xFFFF, (v >> ((raw & 3) * 8)) as u8),
            _ => {
                self.store16(addr, v as u16);
                self.store16(addr + 2, (v >> 16) as u16);
            }
        }
    }

    // The I/O registers.

    fn reg16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.io[at], self.io[at + 1]])
    }

    fn set_reg16(&mut self, at: usize, v: u16) {
        self.io[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    pub fn ie(&self) -> u16 {
        self.reg16(0x200)
    }

    pub fn iflags(&self) -> u16 {
        self.reg16(0x202)
    }

    /// Ask for interrupts `bits`.
    pub fn request(&mut self, bits: u16) {
        self.request_at(bits, self.cycles);
    }

    /// Ask for interrupts `bits`, at clock `when`.
    fn request_at(&mut self, bits: u16, when: u64) {
        let f = self.iflags() | bits;
        self.set_reg16(0x202, f);
        self.irq_from(when);
    }

    fn update_irq(&mut self) {
        self.irq_from(self.cycles);
    }

    /// An interrupt asked for and enabled at `when` reaches the processor a little later.
    fn irq_from(&mut self, when: u64) {
        let pending = self.ie() & self.iflags() & 0x3FFF != 0;
        if !pending {
            self.irq_at = u64::MAX;
        } else if self.irq_at == u64::MAX {
            self.irq_at = when + IRQ_DELAY;
            self.next_event = self.next_event.min(self.irq_at);
        }
        if self.irq_at <= self.cycles {
            self.halted = false;
        }
        self.irq_line = pending && self.io[0x208] & 1 != 0;
    }

    /// An interrupt reaches the processor now.
    pub fn irq_due(&self) -> bool {
        self.irq_line && self.cycles >= self.irq_at
    }

    fn io_read16(&mut self, addr: u32) -> u16 {
        self.io_read8(addr) as u16 | (self.io_read8(addr + 1) as u16) << 8
    }

    fn io_read8(&mut self, addr: u32) -> u8 {
        let a = (addr & 0x00FF_FFFF) as usize;
        let open = |s: &Bus| (s.open_bus() >> ((addr & 3) * 8)) as u8;
        if a >= 0x400 {
            // Mirrors of 0x04000800 every 64K; the rest reads nothing.
            if a & 0xFFFF == 0x800 || a & 0xFFFF == 0x801 {
                return self.io[0x300 + (a & 1)];
            }
            return open(self);
        }
        // Registers that cannot be read give what is on the bus; some bits of the others
        // are not kept, and read as 0.
        if (4..8).contains(&a) && self.step_at >= self.screen_at() {
            self.catch_up(self.step_at);
        }
        match io_mask(a & !1) {
            Some(m) => {
                let v = self.io_value(a);
                v & (m >> ((a & 1) * 8)) as u8
            }
            None => open(self),
        }
    }

    /// The serial port's mode: 0 and 1 send 8 and 32 bits, 2 is for several consoles, 3 the
    /// UART; 4 the pins by hand, 5 the JOY bus. (No cable is ever plugged in.)
    fn sio_mode(&self) -> u32 {
        match (self.io[0x135] >> 6, (self.io[0x129] >> 4) & 3) {
            (2, _) => 4,
            (3, _) => 5,
            (_, m) => m as u32,
        }
    }

    /// One of the serial port's registers as read, with nothing at the cable's other end:
    /// its lines are pulled high. By mGBA's suite.
    fn sio_value(&self, a: usize) -> u16 {
        let reg = |a: usize| self.io[a] as u16 | (self.io[a + 1] as u16) << 8;
        let mode = self.sio_mode();
        match a {
            // The 32 bits sent and received; the others' data only comes down the cable.
            0x120 | 0x122 if mode == 1 => reg(a),
            0x128 => match (self.io[0x129] >> 4) & 3 {
                // Several consoles: this one is not the first, and all are ready.
                2 => (reg(a) & 0x7F83) | 0x000C,
                // The UART: nothing received, room to send.
                3 => (reg(a) & 0x7F8F) | 0x0020,
                _ => (reg(a) & 0x7F8B) | 0x0004,
            },
            0x12A if mode != 3 => reg(a),
            0x134 => {
                let v = reg(a);
                let lines = match mode {
                    // By hand: what is put out on the lines set to output, high on the rest.
                    4 => (v & (v >> 4) | !(v >> 4)) & 0xF,
                    5 => 0xC,
                    // Its clock rests high, and its output where the game leaves it.
                    0 | 1 => 0x5 | (self.io[0x128] as u16 & 8),
                    _ => 0xF,
                };
                (v & 0xC1F0) | lines
            }
            0x140 => reg(a) & 0x0040,
            0x158 => reg(a) & 0x0030,
            _ => 0,
        }
    }

    /// The serial port's control was written: a transfer of 8 or 32 bits by the console's
    /// own clock (a quarter or two megahertz) goes ahead with nothing plugged in.
    fn sio_control(&mut self) {
        let c = self.io[0x128];
        if c & 0x80 == 0 || self.sio_mode() > 1 || c & 1 == 0 {
            self.sio_at = u64::MAX;
        } else if self.sio_at == u64::MAX {
            let bits = if self.sio_mode() == 1 { 32 } else { 8 };
            self.sio_at = self.cycles + bits * if c & 2 != 0 { 8 } else { 64 } + SIO_DELAY;
            self.next_event = self.next_event.min(self.sio_at);
        }
    }

    /// The transfer is over: ones came in on the empty line.
    fn sio_done(&mut self, when: u64) {
        self.sio_at = u64::MAX;
        self.io[0x128] &= 0x7F;
        if self.sio_mode() == 1 {
            self.io[0x120..0x124].fill(0xFF);
        } else {
            self.io[0x12A] = 0xFF;
        }
        if self.io[0x129] & 0x40 != 0 {
            self.request_at(IRQ_SERIAL, when);
        }
    }

    /// An I/O register's byte as kept (before its mask).
    fn io_value(&mut self, a: usize) -> u8 {
        match a {
            0x004 => {
                let mut v = self.io[4] & 0xF8;
                if (VISIBLE..LINES - 1).contains(&self.vcount) {
                    v |= 1;
                }
                if self.in_hblank {
                    v |= 2;
                }
                if self.vcount == self.io[5] as u32 {
                    v |= 4;
                }
                v
            }
            0x006 => self.vcount as u8,
            0x007 => 0,
            0x100..=0x10F => {
                let t = (a - 0x100) / 4;
                if a & 3 < 2 {
                    let c = self.timer_count(t);
                    (c >> ((a & 1) * 8)) as u8
                } else {
                    (self.timers[t].ctrl >> ((a & 1) * 8)) as u8
                }
            }
            0x130 => !(self.keys as u8),
            0x131 => !((self.keys >> 8) as u8) & 3,
            0x132 | 0x133 => self.io[a],
            0x120..=0x15B => (self.sio_value(a & !1) >> ((a & 1) * 8)) as u8,
            _ => self.io[a],
        }
    }

    fn io_write8(&mut self, addr: u32, v: u8) {
        self.io_write8_now(addr, v);
        // (A line some register now watches is an event again.)
        if !self.soft() {
            self.next_event = self.next_event.min(self.screen_at());
        }
    }

    fn io_write8_now(&mut self, addr: u32, v: u8) {
        self.stop = true;
        self.exact_stale = true;
        // What is due happens first (a timer's overflow with the reload it had then, the
        // lines gone by unwatched).
        if self.cycles >= self.due_at() {
            self.events();
        }
        let a = (addr & 0x00FF_FFFF) as usize;
        if a >= 0x400 {
            return;
        }
        // The display's registers: the picture is drawn from them. A reference point
        // written, even the same again, starts its background from there on this line.
        if a < 0x56 && (self.io[a] != v || (0x28..0x40).contains(&a)) {
            self.ppu.changed();
        }
        match a {
            0x004 => self.io[4] = (self.io[4] & 7) | (v & 0xF8),
            0x006 | 0x007 => {}
            0x028..=0x02F => {
                self.io[a] = v;
                self.ppu.latch_ref(&self.io, 2);
            }
            0x038..=0x03F => {
                self.io[a] = v;
                self.ppu.latch_ref(&self.io, 3);
            }
            0x0A0..=0x0A7 => {
                self.io[a] = v;
                let f = (a - 0xA0) / 4;
                self.fifo[f] = (self.fifo[f] + 1).min(32);
            }
            0x0B0..=0x0DF => {
                self.io[a] = v;
                let ch = (a - 0xB0) / 12;
                if a == 0xBB + ch * 12 {
                    self.dma_control(ch);
                }
            }
            0x100..=0x10F => {
                let t = (a - 0x100) / 4;
                // A reload written as the timer overflows comes a clock too late for it.
                if a & 2 == 0 && self.timers[t].at <= self.cycles + 1 {
                    let at = self.timers[t].at;
                    self.timer_overflow(t, at);
                }
                match a & 3 {
                    0 => self.timers[t].reload = (self.timers[t].reload & 0xFF00) | v as u16,
                    1 => self.timers[t].reload = (self.timers[t].reload & 0xFF) | (v as u16) << 8,
                    2 => self.timer_control(t, v as u16),
                    _ => {}
                }
            }
            0x130 | 0x131 => {}
            0x132 | 0x133 => {
                self.io[a] = v;
                self.check_keypad();
            }
            0x128 | 0x129 | 0x134 | 0x135 => {
                self.io[a] = v;
                self.sio_control();
            }
            // (The JOY bus's flags are cleared by writing them: none is ever set.)
            0x124..=0x127 | 0x150..=0x157 => {}
            0x200 | 0x201 => {
                self.io[a] = v;
                self.update_irq();
            }
            0x202 | 0x203 => {
                self.io[a] &= !v;
                self.update_irq();
            }
            0x204 | 0x205 => {
                self.io[a] = v;
                let w = self.reg16(0x204);
                let was = self.prefetch_on;
                self.set_waits(w);
                // The prefetch buffer switched on begins with nothing.
                if self.prefetch_on && !was {
                    self.credit = 0;
                }
            }
            0x208 => {
                self.io[a] = v & 1;
                self.update_irq();
            }
            0x301 => {
                // HALTCNT: halt (stop is the same here).
                self.halted = true;
                self.update_irq();
            }
            _ => self.io[a] = v,
        }
    }

    /// The buttons now (bits of KEYINPUT, held set).
    pub fn set_keys(&mut self, keys: u16) {
        self.keys = keys;
        self.check_keypad();
    }

    fn check_keypad(&mut self) {
        let cnt = self.reg16(0x132);
        if cnt & (1 << 14) == 0 {
            return;
        }
        let want = cnt & 0x3FF;
        let hit = if cnt & (1 << 15) != 0 {
            self.keys & want == want
        } else {
            self.keys & want != 0
        };
        if hit && want != 0 {
            self.request(IRQ_KEYPAD);
        }
    }

    // Timers.

    fn timer_count(&self, t: usize) -> u16 {
        self.timer_count_at(t, self.cycles)
    }

    fn timer_count_at(&self, t: usize, now: u64) -> u16 {
        let tm = &self.timers[t];
        if tm.ctrl & 0x80 == 0 || (t > 0 && tm.ctrl & 4 != 0) {
            return tm.count;
        }
        let shift = PRESCALE[(tm.ctrl & 3) as usize];
        // A divided timer ticks when the clock passes a multiple of its divider.
        let n = if now > tm.since {
            (now >> shift) - (tm.since >> shift)
        } else {
            0
        };
        let c = tm.count as u64 + n;
        if c <= 0xFFFF {
            return c as u16;
        }
        // Past an overflow not yet seen to (it is, after this instruction): counting on
        // from the reload.
        let period = 0x10000 - tm.reload as u64;
        (tm.reload as u64 + (c - 0x10000) % period) as u16
    }

    fn timer_control(&mut self, t: usize, v: u16) {
        // A write reaches the timer a clock after it is made.
        let now = self.cycles + 1;
        if self.timers[t].at <= now {
            let at = self.timers[t].at;
            self.timer_overflow(t, at);
        }
        let count = self.timer_count_at(t, now);
        let tm = &mut self.timers[t];
        let was_on = tm.ctrl & 0x80 != 0;
        tm.count = count;
        tm.since = now;
        tm.ctrl = v & 0xC7;
        if !was_on && v & 0x80 != 0 {
            tm.count = tm.reload;
            // And one switched on starts counting a clock after that.
            tm.since = now + 1;
        }
        self.schedule_timer(t);
    }

    fn schedule_timer(&mut self, t: usize) {
        let tm = &mut self.timers[t];
        if tm.ctrl & 0x80 == 0 || (t > 0 && tm.ctrl & 4 != 0) {
            tm.at = u64::MAX;
            return;
        }
        let shift = PRESCALE[(tm.ctrl & 3) as usize];
        tm.at = ((tm.since >> shift) + (0x10000 - tm.count as u64)) << shift;
        self.next_event = self.next_event.min(tm.at);
    }

    /// Timer `t` overflowed at `when`.
    fn timer_overflow(&mut self, t: usize, when: u64) {
        let tm = &mut self.timers[t];
        tm.count = tm.reload;
        tm.since = when;
        let irq = tm.ctrl & 0x40 != 0;
        self.schedule_timer(t);
        if irq {
            self.request_at(IRQ_TIMER0 << t, when);
        }
        if t < 2 {
            self.fifo_tick(t);
        }
        if t < 3 {
            let next = &mut self.timers[t + 1];
            if next.ctrl & 0x84 == 0x84 {
                next.count = next.count.wrapping_add(1);
                if next.count == 0 {
                    self.timer_overflow(t + 1, when);
                }
            }
        }
    }

    /// A sound timer went by: each FIFO it drives plays a sample, and asks DMA for more
    /// when half empty.
    fn fifo_tick(&mut self, t: usize) {
        let cnt = self.reg16(0x82);
        if self.io[0x84] & 0x80 == 0 {
            return;
        }
        for f in 0..2 {
            let timer = (cnt >> (10 + f * 4)) & 1;
            let on = cnt & (3 << (8 + f * 4)) != 0;
            if timer as usize != t || !on {
                continue;
            }
            self.fifo[f] = self.fifo[f].saturating_sub(1);
            if self.fifo[f] <= 16 {
                let target = 0x0400_00A0 + f as u32 * 4;
                for ch in 1..3 {
                    let d = self.dma[ch];
                    if d.ctrl & 0x8000 != 0 && (d.ctrl >> 12) & 3 == 3 && d.dst == target {
                        self.run_dma(ch);
                        break;
                    }
                }
            }
        }
    }

    // DMA.

    fn dma_control(&mut self, ch: usize) {
        let base = 0xB0 + ch * 12;
        let ctrl = self.reg16(base + 10);
        let was = self.dma[ch].ctrl & 0x8000 != 0;
        self.dma[ch].ctrl = ctrl;
        if ctrl & 0x8000 == 0 || was {
            return;
        }
        let src = u32::from_le_bytes(self.io[base..base + 4].try_into().unwrap());
        let dst = u32::from_le_bytes(self.io[base + 4..base + 8].try_into().unwrap());
        let d = &mut self.dma[ch];
        d.src = src & if ch == 0 { 0x07FF_FFFF } else { 0x0FFF_FFFF };
        d.dst = dst & if ch == 3 { 0x0FFF_FFFF } else { 0x07FF_FFFF };
        self.reload_count(ch);
        if (ctrl >> 12) & 3 == 0 {
            // It takes the bus two clocks on, the processor going on meanwhile.
            self.dma_now |= 1 << ch;
            self.dma_at = self.dma_at.min(self.cycles + DMA_DELAY);
            self.next_event = self.next_event.min(self.dma_at);
        }
    }

    /// The DMA channels started by a write take the bus.
    fn dma_due(&mut self) {
        self.dma_at = u64::MAX;
        let due = std::mem::take(&mut self.dma_now);
        for ch in 0..4 {
            if due & (1 << ch) != 0 && self.dma[ch].ctrl & 0x8000 != 0 {
                self.run_dma(ch);
            }
        }
    }

    fn reload_count(&mut self, ch: usize) {
        let base = 0xB0 + ch * 12;
        let n = self.reg16(base + 8) as u32;
        self.dma[ch].count = match (ch, n) {
            (3, 0) => 0x10000,
            (_, 0) => 0x4000,
            (3, n) => n,
            (_, n) => n & 0x3FFF,
        };
    }

    /// The DMA channels waiting for `timing` (1 vertical blank, 2 horizontal) go.
    fn dma_on(&mut self, timing: u16, when: u64) {
        for ch in 0..4 {
            let c = self.dma[ch].ctrl;
            if c & 0x8000 != 0 && (c >> 12) & 3 == timing {
                self.dma_now |= 1 << ch;
                self.dma_at = self.dma_at.min(when + DMA_DELAY);
            }
        }
    }

    fn run_dma(&mut self, ch: usize) {
        let d = self.dma[ch];
        let ctrl = d.ctrl;
        let timing = (ctrl >> 12) & 3;
        let fifo = timing == 3 && (ch == 1 || ch == 2);
        let word = ctrl & (1 << 10) != 0 || fifo;
        let size = if word { 4 } else { 2 };
        let (count, dst_step) = if fifo {
            (4, 0i32)
        } else {
            let step = match (ctrl >> 5) & 3 {
                0 | 3 => size,
                1 => -size,
                _ => 0,
            };
            (d.count, step)
        };
        let src_step = match (ctrl >> 7) & 3 {
            _ if (0x0800_0000..0x0E00_0000).contains(&d.src) => size,
            0 | 3 => size,
            1 => -size,
            _ => 0,
        };
        if ch == 3 && self.save.is_eeprom() && (0x0D00_0000..0x0E00_0000).contains(&d.dst) {
            self.save.eeprom_dma(count);
        }
        let (mut src, mut dst) = (d.src, d.dst);
        // A clock before it and one after are the bus changing hands.
        let began = self.cycles;
        self.idle(1);
        let rom = |a: u32| (0x0800_0000..0x0E00_0000).contains(&a);
        if rom(src) {
            self.stop_prefetch();
        } else if rom(dst) {
            self.credit += self.n16[((src >> 24) & 15) as usize] as u32;
            self.stop_prefetch();
        }
        let touched = rom(src) || rom(dst);
        self.cycles += 1;
        for i in 0..count {
            // The first unit's accesses are nonsequential, the rest sequential (and the
            // first write too, from the cartridge to the cartridge).
            let r = |a: u32| ((a >> 24) & 15) as usize;
            self.cycles += match (word, i == 0) {
                (true, true) if rom(src) && rom(dst) => self.n32[r(src)] + self.s32[r(dst)],
                (false, true) if rom(src) && rom(dst) => self.n16[r(src)] + self.s16[r(dst)],
                (true, true) => self.n32[r(src)] + self.n32[r(dst)],
                (true, false) => self.s32[r(src)] + self.s32[r(dst)],
                (false, true) => self.n16[r(src)] + self.n16[r(dst)],
                (false, false) => self.s16[r(src)] + self.s16[r(dst)],
            } as u64;
            // Nothing below the work memory (the BIOS included) can be read by DMA, nor
            // the cartridge by DMA 0 (its addresses wrap below 0x08000000): those give
            // the last value carried again.
            let readable = (0x0200_0000..0x1000_0000).contains(&src);
            if word {
                if readable {
                    self.dma_latch = self.load32(src & !3);
                }
                self.store32(dst & !3, self.dma_latch);
            } else {
                if readable {
                    let v = self.load16(src & !1) as u32;
                    self.dma_latch = v * 0x0001_0001;
                }
                self.store16(dst & !1, (self.dma_latch >> ((dst & 2) * 8)) as u16);
            }
            src = src.wrapping_add(src_step as u32);
            dst = dst.wrapping_add(dst_step as u32);
        }
        // The bus was DMA's: the processor's next fetch is not sequential. The prefetch
        // buffer went on meanwhile, if the cartridge was left alone.
        self.nonseq = true;
        self.dma_r15 = self.prefetch;
        if touched {
            self.credit = 0;
            self.cut = true;
        } else {
            self.credit =
                (self.credit as u64 + (self.cycles - began)).min(CREDIT_MOST as u64) as u32;
        }
        if fifo {
            let f = ((d.dst - 0x0400_00A0) / 4) as usize;
            self.fifo[f] = (self.fifo[f] + 16).min(32);
        }
        self.dma[ch].src = src;
        self.dma[ch].dst = if fifo { d.dst } else { dst };
        if ctrl & (1 << 14) != 0 {
            self.request(IRQ_DMA0 << ch);
        }
        if ctrl & (1 << 9) != 0 && timing != 0 {
            self.reload_count(ch);
            if (ctrl >> 5) & 3 == 3 {
                let base = 0xB0 + ch * 12 + 4;
                let dst = u32::from_le_bytes(self.io[base..base + 4].try_into().unwrap());
                self.dma[ch].dst = dst & if ch == 3 { 0x0FFF_FFFF } else { 0x07FF_FFFF };
            }
        } else {
            self.dma[ch].ctrl &= !0x8000;
            let at = 0xB0 + ch * 12 + 11;
            self.io[at] &= 0x7F;
        }
    }

    // The clock.

    /// Do what is due: the screen's lines, the timers.
    pub fn events(&mut self) {
        loop {
            if self.dma_at <= self.cycles {
                self.dma_due();
            }
            if self.sio_at <= self.cycles {
                self.sio_done(self.sio_at);
            }
            let mut next = self.dma_at.min(self.sio_at);
            for t in 0..4 {
                let at = self.timers[t].at;
                if at <= self.cycles {
                    self.timer_overflow(t, at);
                }
                next = next.min(self.timers[t].at);
            }
            let screen = self.screen_at();
            if screen <= self.cycles {
                self.screen_event(screen);
                continue;
            }
            // Lines nobody watches go by unstopped, up to the picture's end; whatever looks
            // at the line catches them up first (see `soft`).
            let screen = if self.soft() {
                self.picture_end()
            } else {
                screen
            };
            if self.irq_at <= self.cycles {
                self.halted = false;
            } else {
                next = next.min(self.irq_at);
            }
            self.next_event = next.min(screen);
            if self.next_event > self.cycles {
                break;
            }
        }
        self.set_exact();
    }

    /// Sets `link_at` by the events and `stop` as they are now.
    pub fn relink(&mut self) {
        self.link_at = if self.stop {
            (self.cycles as u32).wrapping_sub(1 << 30)
        } else {
            (self.next_event.min(self.cycles + (1 << 30)) as u32).wrapping_sub(1)
        };
    }

    /// Work out [`exact_at`](Self::exact_at): the next timer overflow that asks for an
    /// interrupt the game has let in, or the next blank or line that does or starts a DMA.
    pub fn set_exact(&mut self) {
        let ie = self.ie();
        let mut at = u64::MAX;
        // A timer counting another's overflows asks at that one's.
        let mut asks = false;
        for t in (0..4).rev() {
            let ctrl = self.timers[t].ctrl;
            asks = (ctrl & 0x40 != 0 && ie & (8 << t) != 0)
                || (asks && t < 3 && self.timers[t + 1].ctrl & 4 != 0);
            if asks {
                at = at.min(self.timers[t].at);
            }
        }
        let dma = |timing: u16| {
            self.dma
                .iter()
                .any(|d| d.ctrl & 0x8000 != 0 && (d.ctrl >> 12) & 3 == timing)
        };
        let stat = self.io[4];
        let seen = if self.soft() {
            // (Only the picture's end is an event then.)
            if (stat & 0x08 != 0 && ie & 1 != 0) || dma(1) {
                at = at.min(self.picture_end());
            }
            false
        } else if !self.in_hblank {
            (stat & 0x10 != 0 && ie & 2 != 0) || (self.vcount < VISIBLE && dma(2))
        } else {
            let line = (self.vcount + 1) % LINES;
            (line == VISIBLE && ((stat & 0x08 != 0 && ie & 1 != 0) || dma(1)))
                || (line == self.io[5] as u32 && stat & 0x20 != 0 && ie & 4 != 0)
        };
        if seen {
            at = at.min(self.line_start + if self.in_hblank { LINE } else { HDRAW });
        }
        self.exact_at = at.min(self.sio_at);
        // (Kept near the clock: recompiled code compares the bottom halves.)
        self.near_at = at.min(self.cycles + (1 << 30));
        self.exact_stale = false;
    }

    /// When the line next changes (H-blank begins or a new line).
    pub fn screen_at(&self) -> u64 {
        self.line_start + if self.in_hblank { LINE } else { HDRAW }
    }

    /// When the next picture's lines are over (V-blank begins).
    fn picture_end(&self) -> u64 {
        let lines = (VISIBLE + LINES - 1 - self.vcount) % LINES + 1;
        self.line_start + lines as u64 * LINE
    }

    /// The next event, or line change nobody watches, from now: the lines gone by caught
    /// up first (which changes nothing anything has seen yet).
    pub fn wake_at(&mut self) -> u64 {
        if self.screen_at() <= self.cycles {
            self.catch_up(self.cycles);
        }
        self.due_at()
    }

    /// The next event, or a line change nobody watches if that is sooner.
    pub fn due_at(&self) -> u64 {
        self.next_event.min(self.screen_at())
    }

    /// Whether the line's changes may go by unwatched: in a picture not drawn, with no
    /// interrupt or DMA on H-blank or a line, the line is only seen by reading DISPSTAT or
    /// VCOUNT, and moves on only the affine backgrounds' reference points (from registers
    /// any write to catches the lines up first). The picture's end stays an event.
    pub fn soft(&self) -> bool {
        !self.draw
            && self.io[4] & 0x30 == 0
            && !self.dma.iter().enumerate().any(|(ch, d)| {
                let timing = (d.ctrl >> 12) & 3;
                d.ctrl & 0x8000 != 0 && (timing == 2 || (timing == 3 && ch == 3))
            })
    }

    /// The lines that went by unwatched up to `to`, caught up.
    pub fn catch_up(&mut self, to: u64) {
        loop {
            let at = self.screen_at();
            if at > to {
                break;
            }
            self.screen_event(at);
        }
    }

    /// Lines watched again (a picture to draw): they are events.
    pub fn harden(&mut self) {
        self.next_event = self.next_event.min(self.screen_at());
        self.exact_stale = true;
    }

    fn screen_event(&mut self, when: u64) {
        if !self.in_hblank {
            self.in_hblank = true;
            if self.vcount < VISIBLE {
                if self.draw {
                    let t = self.timed.then(std::time::Instant::now);
                    self.ppu.render_line(&self.io, self.vcount);
                    if let Some(t) = t {
                        self.spent[2] += t.elapsed().as_nanos() as u64;
                    }
                }
                self.ppu.next_line(&self.io);
                // (Its DMA takes the bus six clocks after the flag, as its interrupt is asked
                // for: by mGBA's suite.)
                self.dma_on(2, when + 6 - DMA_DELAY);
            }
            if self.io[4] & 0x10 != 0 {
                // (Its interrupt comes six clocks after the flag.)
                self.request_at(IRQ_HBLANK, when + 6);
            }
            return;
        }
        self.in_hblank = false;
        self.line_start = when;
        self.vcount = (self.vcount + 1) % LINES;
        if self.vcount == VISIBLE {
            self.frame_done = true;
            if self.draw {
                let t = self.timed.then(std::time::Instant::now);
                self.ppu.picture_done();
                if let Some(t) = t {
                    self.spent[2] += t.elapsed().as_nanos() as u64;
                }
            }
            self.ppu.vblank(&self.io);
            if self.io[4] & 0x08 != 0 {
                self.request(IRQ_VBLANK);
            }
            self.dma_on(1, when);
        }
        if self.vcount == self.io[5] as u32 && self.io[4] & 0x20 != 0 {
            self.request(IRQ_VCOUNT);
        }
    }

    /// Halted: wait to the next event.
    pub fn skip(&mut self) {
        if self.next_event > self.cycles {
            // (The prefetch buffer reads on while the processor stands still.)
            let more = (self.next_event - self.cycles).min(CREDIT_MOST as u64) as u32;
            self.credit = (self.credit + more).min(CREDIT_MOST);
            self.cycles = self.next_event;
        }
    }

    pub fn snap(&mut self, s: &mut Snap) {
        self.catch_up(self.cycles);
        s.bytes(&mut self.ewram);
        s.bytes(&mut self.iwram);
        s.bytes(&mut self.io);
        self.ppu.snap(s);
        self.save.snap(s);
        s.u64(&mut self.cycles);
        s.u64(&mut self.next_event);
        s.u64(&mut self.line_start);
        s.bool(&mut self.in_hblank);
        s.u32(&mut self.vcount);
        s.bool(&mut self.halted);
        s.bool(&mut self.waiting);
        s.bool(&mut self.irq_line);
        for t in &mut self.timers {
            s.u16(&mut t.reload);
            s.u16(&mut t.ctrl);
            s.u16(&mut t.count);
            s.u64(&mut t.since);
            s.u64(&mut t.at);
        }
        for d in &mut self.dma {
            s.u32(&mut d.src);
            s.u32(&mut d.dst);
            s.u32(&mut d.count);
            s.u16(&mut d.ctrl);
        }
        s.bytes(&mut self.fifo);
        s.u32(&mut self.bios_latch);
        s.bool(&mut self.in_bios);
        self.rtc.snap(s);
        s.later_u32(&mut self.dma_latch);
        s.later_u64(&mut self.irq_at);
        // What the bus was last used for, the prefetch buffer, and a DMA yet to take the
        // bus: missing from an older moment, as after a jump with nothing waiting.
        if s.reading() {
            (self.nonseq, self.refill, self.cut, self.dma_now) = (false, false, false, 0);
            self.halt_back = false;
            (self.credit, self.run, self.dma_at) = (0, 1, u64::MAX);
        }
        let mut used = self.nonseq as u32
            | (self.refill as u32) << 1
            | (self.cut as u32) << 2
            | (self.halt_back as u32) << 3
            | (self.dma_now as u32) << 8;
        s.later_u32(&mut used);
        (self.nonseq, self.refill, self.cut) = (used & 1 != 0, used & 2 != 0, used & 4 != 0);
        self.halt_back = used & 8 != 0;
        self.dma_now = (used >> 8) as u8;
        s.later_u32(&mut self.credit);
        s.later_u32(&mut self.run);
        s.later_u64(&mut self.dma_at);
        if s.reading() {
            self.sio_at = u64::MAX;
        }
        s.later_u64(&mut self.sio_at);
        self.exact_stale = true;
        let w = self.reg16(0x204);
        self.set_waits(w);
    }
}

/// Pages of work memory recompiled code can come from: 1024 external, 128 internal.
pub const CODE_PAGES: usize = 1024 + 128;

/// The page of work memory `addr` is in, if it is in work memory.
#[inline]
pub fn code_page(addr: u32) -> Option<usize> {
    match addr >> 24 {
        2 => Some(((addr & 0x3FFFF) >> 8) as usize),
        3 => Some(1024 + ((addr & 0x7FFF) >> 8) as usize),
        _ => None,
    }
}

/// Where a video memory address is: 96K, the last 32K mirrored over the 128K.
#[inline]
fn vram_index(addr: u32) -> usize {
    let a = (addr & 0x1FFFF) as usize;
    if a >= 0x18000 {
        a - 0x8000
    } else {
        a
    }
}

/// The bits of the I/O register at `a` (even) that read back; `None` for one that cannot
/// be read at all (what is on the bus is read: open bus). Unused ones within the sound and
/// the rest read 0.
fn io_mask(a: usize) -> Option<u16> {
    Some(match a {
        0x000 => 0xFFFF,
        0x002 => 0xFFFF,
        0x004 => 0xFFFF,
        0x006 => 0x00FF,
        0x008 | 0x00A => 0xDFFF,
        0x00C | 0x00E => 0xFFFF,
        0x010..=0x046 => return None,
        0x048 | 0x04A => 0x3F3F,
        0x04C | 0x04E => return None,
        0x050 => 0x3FFF,
        0x052 => 0x1F1F,
        0x054..=0x05E => return None,
        0x060 => 0x007F,
        0x062 => 0xFFC0,
        0x064 => 0x4000,
        0x068 => 0xFFC0,
        0x06C => 0x4000,
        0x070 => 0x00E0,
        0x072 => 0xE000,
        0x074 => 0x4000,
        0x078 => 0xFF00,
        0x07C => 0x40FF,
        0x080 => 0xFF77,
        0x082 => 0x770F,
        // The sound's on flags: no channel plays here.
        0x084 => 0x0080,
        0x088 => 0xC3FE,
        0x066 | 0x06A | 0x06E | 0x076 | 0x07A | 0x07E | 0x086 | 0x08A => 0,
        0x08C | 0x08E => return None,
        0x090..=0x09E => 0xFFFF,
        0x0A0..=0x0AE => return None,
        0x0B0..=0x0DE => match (a - 0xB0) % 12 {
            8 => 0,
            10 if a == 0xDE => 0xFFE0,
            10 => 0xF7E0,
            _ => return None,
        },
        0x0E0..=0x0FE => return None,
        0x100..=0x10E => 0xFFFF,
        0x110..=0x11E => return None,
        0x200 | 0x202 => 0x3FFF,
        0x204 => 0xDFFF,
        0x208 => 0x0001,
        0x136 | 0x142 | 0x15A | 0x206 | 0x20A => 0,
        0x300 => 0x00FF,
        0x302 => 0,
        _ => 0xFFFF,
    })
}
