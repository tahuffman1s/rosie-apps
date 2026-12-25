//! Everything the processor talks to: memory, the cartridge, timers, buttons and the
//! picture. Each access is one machine cycle, and the rest of the machine moves with it.

use super::apu::Apu;
use super::cart::Cart;
use super::ppu::Ppu;
use super::state::{Layout, Reader, StateError, Writer};
use super::Model;

/// How many cycles the processor stands still for a speed switch.
const SWITCH_PAUSE: u32 = 0x8000;

pub struct Bus {
    pub cart: Cart,
    pub ppu: Ppu,
    pub model: Model,
    /// The colour console's extras are there: a colour cartridge in a colour console.
    pub cgb: bool,
    /// A colour console, whatever the cartridge.
    hw_cgb: bool,
    pub(crate) wram: Vec<u8>,
    wram_bank: usize,
    hram: [u8; 0x7F],
    pub ie: u8,
    pub iflag: u8,
    div: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    tima_reload: bool,
    /// TIMA took TMA's value in this very cycle: a write to it now is lost.
    tima_reloaded: bool,
    p1: u8,
    /// Held buttons: right, left, up, down, A, B, select, start from bit 0.
    buttons: u8,
    sb: u8,
    sc: u8,
    /// Bits still to go of a transfer on the link cable, clocked off the divider.
    serial_left: u32,
    /// What the program sent down the link cable, when someone is listening (tests).
    pub serial_out: Option<Vec<u8>>,
    apu: Apu,
    key1: bool,
    pub double: bool,
    hdma: [u8; 4],
    hdma_len: u8,
    hdma_on: bool,
    dma: u8,
    /// The copy into object memory: a cycle to start, then a byte a cycle for 160 cycles,
    /// during which the program cannot reach object memory.
    dma_src: u16,
    dma_pos: u8,
    dma_on: bool,
    dma_wait: u8,
    /// Object memory is busy with the copy in this cycle.
    dma_busy: bool,
    /// Something in [`Bus::tick_rest`] has work to do.
    busy: bool,
    /// The divider bits below the one that steps the sound sequencer, less the top one:
    /// all clear when that bit rises or falls.
    seq_mask: u16,
    /// Where the divider stood when the sound chip was last brought up to date.
    apu_div: u16,
    /// A step of the sound sequencer is due a cycle late.
    seq_late: bool,
    /// Cycles the processor has to wait for a video memory copy.
    pub stall: u32,
    /// Cycles left of the standstill after a speed switch.
    pub pause: u32,
    /// Cycles the divider is still held at zero after a speed switch.
    div_hold: u8,
    /// The processor is halted (a line-by-line copy waits for it).
    pub halted: bool,
    misc: [u8; 4],
    /// A halted processor goes a cycle at a time (a test holds [`Bus::doze`] to that).
    #[cfg(test)]
    pub no_doze: bool,
}

impl Bus {
    pub fn new(cart: Cart, model: Model) -> Bus {
        let hw_cgb = model.is_color();
        let cgb = hw_cgb && cart.cgb;
        // Work memory holds whatever it woke up with: noise, the same every time here.
        let mut noise = 0x2545_F491_4F6C_DD1Du64;
        let wram = (0..0x8000)
            .map(|_| {
                noise ^= noise << 13;
                noise ^= noise >> 7;
                noise ^= noise << 17;
                (noise >> 32) as u8
            })
            .collect();
        let mut ppu = Ppu::new(model, cgb);
        if !hw_cgb {
            ppu.boot_logo(&cart.rom[0x104..0x134]);
        }
        // The divider has counted since the power came on: how long each boot program
        // takes is known to the cycle.
        let div = match model {
            Model::Dmg0 => 0x182C,
            Model::Dmg | Model::Mgb => 0xABC8,
            Model::Sgb | Model::Sgb2 => {
                // The Super Game Boy sends the cartridge header to the console under it
                // a bit at a time, and a one goes a cycle quicker than a zero.
                let ones: u32 = cart.rom[0x104..0x150].iter().map(|b| b.count_ones()).sum();
                0xDC84u16.wrapping_sub(4 * ones as u16)
            }
            Model::Cgb0 if !cgb => 0x2880,
            Model::Cgb0 | Model::CgbC | Model::Cgb => {
                if cgb {
                    0x1E00
                } else {
                    0x2674
                }
            }
            Model::Agb => {
                if cgb {
                    0x1E04
                } else {
                    0x2678
                }
            }
        };
        Bus {
            cart,
            ppu,
            model,
            cgb,
            hw_cgb,
            wram,
            wram_bank: 1,
            hram: [0; 0x7F],
            ie: 0,
            iflag: 0x01,
            div,
            tima: 0,
            tma: 0,
            tac: 0,
            tima_reload: false,
            tima_reloaded: false,
            p1: if hw_cgb || matches!(model, Model::Sgb | Model::Sgb2) {
                0x30
            } else {
                0
            },
            buttons: 0,
            sb: 0,
            sc: 0,
            serial_left: 0,
            serial_out: None,
            apu: Apu::new(hw_cgb, !matches!(model, Model::Sgb | Model::Sgb2)),
            key1: false,
            double: false,
            hdma: [0xFF; 4],
            hdma_len: 0x7F,
            hdma_on: false,
            dma: if hw_cgb { 0 } else { 0xFF },
            dma_src: 0,
            dma_pos: 0,
            dma_on: false,
            dma_wait: 0,
            dma_busy: false,
            busy: true,
            seq_mask: 0x0FFF,
            apu_div: if cgb { 0x1E00 } else { 0xABC8 },
            seq_late: false,
            stall: 0,
            pause: 0,
            div_hold: 0,
            halted: false,
            misc: [0; 4],
            #[cfg(test)]
            no_doze: false,
        }
    }

    pub fn set_buttons(&mut self, held: u8) {
        if held & !self.buttons != 0 {
            self.iflag |= 0x10;
        }
        self.buttons = held;
    }

    fn timer_bit(&self) -> u16 {
        [1 << 9, 1 << 3, 1 << 5, 1 << 7][self.tac as usize & 3]
    }

    /// The divider bit whose fall shifts one bit down the link cable: 8192 a second, or
    /// 32 times that on the colour model's fast clock.
    fn serial_bit(&self) -> u16 {
        if self.cgb && self.sc & 2 != 0 {
            1 << 3
        } else {
            1 << 8
        }
    }

    fn inc_tima(&mut self) {
        let (v, over) = self.tima.overflowing_add(1);
        self.tima = v;
        self.tima_reload = over;
    }

    /// One machine cycle passes.
    #[inline]
    pub fn tick(&mut self) {
        self.tick_clock();
        let dots = if self.double { 2 } else { 4 };
        self.tick_picture(dots);
    }

    #[inline]
    fn tick_clock(&mut self) {
        let old = self.div;
        self.div = old.wrapping_add(4);
        if self.busy {
            self.tick_rest(old);
        }
        // The sound chip's sequencer steps when a high bit of the divider falls, and
        // readies its envelopes when it rises.
        if self.div & self.seq_mask == 0 {
            self.apu_edge(old);
        }
    }

    #[inline]
    fn tick_picture(&mut self, dots: u32) {
        if self.ppu.tick(dots, &mut self.iflag) && self.hdma_on && !self.halted {
            self.hdma_block();
        }
    }

    /// Let the sound chip catch up with the divider, which is its clock too: it has
    /// to be told at least every time the sequencer's bit changes.
    fn apu_sync(&mut self, div: u16) {
        let ticks = div.wrapping_sub(self.apu_div) >> if self.double { 2 } else { 1 };
        self.apu_div = div;
        self.apu.run(ticks as u32);
    }

    /// The sequencer's bit changed in this cycle. The chip sees that before the
    /// cycle's own ticks.
    fn apu_edge(&mut self, old_div: u16) {
        self.apu_sync(old_div);
        if self.div & (self.seq_mask + 1) == 0 {
            if self.double && self.apu.late() {
                // Out of step with the fast clock, the chip sees it a cycle later.
                self.seq_late = true;
                self.busy = true;
                return;
            }
            self.apu.div_fall(false);
            self.busy |= self.apu.env_pending();
        } else {
            self.apu.div_rise();
        }
    }

    /// The parts of a cycle that are idle most of the time: the timer, the copy into
    /// object memory and the link cable.
    fn tick_rest(&mut self, mut old_div: u16) {
        if self.div_hold != 0 {
            self.div_hold -= 1;
            self.div = 0;
            self.apu_div = 0;
            old_div = 0;
        }
        if self.apu.env_pending() {
            self.apu_sync(old_div);
            self.apu.delayed_envelope();
        }
        if self.seq_late {
            self.seq_late = false;
            self.apu_sync(old_div);
            self.apu.div_fall(false);
        }
        self.tima_reloaded = self.tima_reload;
        if self.tima_reload {
            self.tima_reload = false;
            self.tima = self.tma;
            self.iflag |= 4;
        }
        if self.dma_busy || self.dma_wait != 0 {
            self.dma_tick();
        }
        if self.tac & 4 != 0 && old_div & !self.div & self.timer_bit() != 0 {
            self.inc_tima();
        }
        if self.serial_left > 0 && old_div & !self.div & self.serial_bit() != 0 {
            self.serial_left -= 1;
            if self.serial_left == 0 {
                // Nobody on the other end of the cable: all ones come back.
                self.sb = 0xFF;
                self.sc &= 0x7F;
                self.iflag |= 8;
            }
        }
        self.busy = self.tac & 4 != 0
            || self.apu.env_pending()
            || self.tima_reloaded
            || self.dma_busy
            || self.dma_wait != 0
            || self.serial_left > 0
            || self.div_hold != 0;
    }

    fn dma_tick(&mut self) {
        if self.dma_wait != 0 {
            self.dma_wait -= 1;
            if self.dma_wait == 0 {
                self.dma_on = true;
                self.dma_pos = 0;
                let hi = if self.dma >= 0xE0 {
                    self.dma - 0x20
                } else {
                    self.dma
                };
                self.dma_src = (hi as u16) << 8;
            }
        }
        self.dma_busy = self.dma_on;
        if self.dma_on {
            self.ppu.oam[self.dma_pos as usize] = self.peek_raw(self.dma_src + self.dma_pos as u16);
            self.dma_pos += 1;
            if self.dma_pos == 0xA0 {
                self.dma_on = false;
            }
        }
    }

    /// The processor is halted with nothing to wake it: the cycles to come in which
    /// nothing happens but the divider and the picture's dots counting on (no timer, copy
    /// or cable at work, no step of the sound chip's sequencer, no change of the picture's,
    /// nor one near enough to wake for) go by at once.
    pub fn doze(&mut self) {
        #[cfg(test)]
        if self.no_doze {
            return;
        }
        // (Not past the picture's end: whoever runs a picture at a time goes on from
        // there.)
        if self.busy || self.pause != 0 || self.ppu.frame_done {
            return;
        }
        // Up to the cycle before the sequencer's bit changes.
        let low = self.div & self.seq_mask;
        let by_clock = if low & 3 != 0 {
            u32::MAX
        } else {
            ((self.seq_mask as u32 + 1 - low as u32) / 4).saturating_sub(1)
        };
        let dots = if self.double { 2 } else { 4 };
        let n = by_clock.min(self.ppu.quiet_dots(self.hw_cgb) / dots);
        if n != 0 {
            self.div = self.div.wrapping_add((n * 4) as u16);
            self.ppu.pass(n * dots);
        }
    }

    /// Whether a halted processor should wake: an interrupt is waiting, or the picture is
    /// about to ask for one (the first models look half a cycle later than the colour
    /// ones).
    pub fn wakes(&self) -> bool {
        self.ie & self.iflag & 0x1F != 0 || (!self.hw_cgb && self.ppu.irq_soon(self.ie))
    }

    /// The divider goes to zero; what hangs off a bit that was high sees it fall.
    fn reset_div(&mut self) {
        if self.tac & 4 != 0 && self.div & self.timer_bit() != 0 {
            self.inc_tima();
        }
        self.apu_sync(self.div);
        if self.div & (self.seq_mask + 1) != 0 {
            self.apu.div_fall(true);
        }
        self.div = 0;
        self.apu_div = 0;
        self.busy = true;
    }

    /// Whether STOP will switch speeds.
    pub fn switch_armed(&self) -> bool {
        self.cgb && self.key1
    }

    /// STOP: carries out a speed switch the program has armed, and says whether the
    /// processor now stands still for it. The clock keeps running meanwhile: the divider
    /// goes exactly twice round, and with it the timer and the sound sequencer.
    pub fn stop(&mut self) -> bool {
        if !self.switch_armed() {
            return false;
        }
        let waiting = self.ie & self.iflag & 0x1F != 0;
        // The divider is cleared a cycle into the switch. A timer bit that rose in that
        // very cycle is not seen falling: always for the slowest timer, and on the late
        // revisions for all but the fastest.
        let before = self.div;
        let late = matches!(self.model, Model::Cgb | Model::Agb);
        // The sound chip takes the switch at once: it sees its divider bit fall at the
        // old speed and runs at the new one from here.
        self.apu_sync(self.div);
        if self.div & (self.seq_mask + 1) != 0 {
            self.apu.div_fall(true);
        }
        self.apu.set_double(!self.double);
        self.seq_mask = u16::MAX;
        self.tick_clock();
        // Coming down from double speed the picture loses a dot against the processor,
        // which from then on meets every line one dot later than before.
        self.tick_picture(if self.double { 1 } else { 4 });
        let bit = self.timer_bit();
        if !waiting && (bit == 0x200 || (late && bit != 8)) && before & bit == 0 {
            self.div &= !bit;
        }
        if self.tac & 4 != 0 && self.div & bit != 0 {
            self.inc_tima();
        }
        self.div = 0;
        self.apu_div = 0;
        self.busy = true;
        self.key1 = false;
        self.double = !self.double;
        self.ppu.double = self.double;
        self.ppu.fast = self.double;
        self.seq_mask = if self.double { 0x1FFF } else { 0x0FFF };
        if waiting {
            // The interrupt is taken at once, and the divider is let go a little later.
            self.div_hold = if late { 1 } else { 2 };
            return false;
        }
        self.pause = SWITCH_PAUSE;
        true
    }

    #[inline]
    pub fn rd(&mut self, addr: u16) -> u8 {
        self.tick();
        // FF10 to FF77: what the sound chip shows depends on the very tick.
        if addr.wrapping_sub(0xFF10) < 0x68 {
            self.apu_sync(self.div);
        }
        if addr & 0xFF00 == 0xFE00 {
            self.oam_bug(true);
        }
        self.peek(addr)
    }

    #[inline]
    pub fn wr(&mut self, addr: u16, v: u8) {
        self.tick();
        if addr & 0xFF00 == 0xFE00 {
            self.oam_bug(false);
        }
        self.poke(addr, v);
    }

    /// A cycle in which the processor reads and writes nothing, but still has `addr` on
    /// its address lines: counting a register pair up or down, moving the stack pointer.
    #[inline]
    pub fn idle(&mut self, addr: u16) {
        self.tick();
        if addr & 0xFF00 == 0xFE00 {
            self.oam_bug(false);
        }
    }

    /// The first models' object memory is not protected while the picture chip walks
    /// through it at the start of a line: an address in its range on the processor's
    /// lines, whether or not anything is read or written, makes the chip scribble over
    /// the eight bytes it is at with a mixture of them and the eight before. The mixture
    /// depends on whether the processor was reading. The colour models are free of it.
    #[cold]
    fn oam_bug(&mut self, read: bool) {
        if self.hw_cgb {
            return;
        }
        let Some(row) = self.ppu.scan_row() else {
            return;
        };
        let oam = &mut self.ppu.oam;
        // Sixteen-bit words, counted back from the row being scanned.
        let word = |oam: &[u8; 0xA0], back: usize| {
            let at = row - back * 2;
            u16::from_le_bytes([oam[at], oam[at + 1]])
        };
        let put = |oam: &mut [u8; 0xA0], back: usize, v: u16| {
            let at = row - back * 2;
            [oam[at], oam[at + 1]] = v.to_le_bytes();
        };
        let (this, before, before3) = (word(oam, 0), word(oam, 4), word(oam, 2));
        if !read {
            put(oam, 0, ((this ^ before3) & (before ^ before3)) ^ before3);
            oam.copy_within(row - 6..row, row + 2);
            return;
        }
        // A read does more damage further up, differently on every fourth row.
        let spread = match row {
            0x10 | 0x30 | 0x50 | 0x70 | 0x90 => {
                let two = word(oam, 8);
                put(
                    oam,
                    4,
                    (before & (two | this | before3)) | (two & this & before3),
                );
                oam.copy_within(row - 8..row, row - 16);
                false
            }
            0x20 | 0x40 | 0x60 | 0x80 => {
                let (two, four) = (word(oam, 8), word(oam, 16));
                let all = this & before3 & two & four;
                let v = match row {
                    0x20 => (before & (this | before3 | two | four)) | all,
                    0x40 => {
                        let (c, d, f) = (before3, word(oam, 3), word(oam, 7));
                        (before & (four | two | (!d & f) | c | this)) | (c & two & four)
                    }
                    0x60 => (before & (this | before3 | two | four)) | (before3 & two & four),
                    _ => before | all,
                };
                put(oam, 4, v);
                oam.copy_within(row - 8..row, row - 16);
                oam.copy_within(row - 8..row, row - 32);
                true
            }
            _ => {
                put(oam, 4, before | (this & before3));
                false
            }
        };
        oam.copy_within(row - 8..row, row);
        if spread && row == 0x80 {
            oam.copy_within(row..row + 8, 0);
        }
    }

    /// A byte of work memory in a bank of the colour console's (1 to 7) at
    /// D000-DFFF, whichever bank is switched in; elsewhere as any write.
    pub(crate) fn poke_bank(&mut self, addr: u16, bank: u8, v: u8) {
        if self.cgb && (0xD000..=0xDFFF).contains(&addr) {
            let b = (bank as usize & 7).max(1);
            self.wram[b * 0x1000 + (addr as usize - 0xD000)] = v;
        } else {
            self.poke(addr, v);
        }
    }

    fn wram_at(&self, addr: u16) -> usize {
        let a = addr as usize & 0x1FFF;
        if a < 0x1000 {
            a
        } else {
            self.wram_bank * 0x1000 + (a - 0x1000)
        }
    }

    /// Read without time passing.
    #[inline]
    pub fn peek(&self, addr: u16) -> u8 {
        if self.dma_busy {
            return self.peek_in_dma(addr);
        }
        match addr {
            // Most reads are the program itself.
            0x0000..=0x3FFF => self.cart.rom[self.cart.off0 + addr as usize],
            0x4000..=0x7FFF => self.cart.rom[self.cart.off1 + (addr as usize - 0x4000)],
            0x8000..=0x9FFF if self.ppu.vram_rlock => 0xFF,
            0xFE00..=0xFE9F if self.ppu.oam_rlock => 0xFF,
            _ => self.peek_raw(addr),
        }
    }

    /// A read while the copy into object memory runs. The copy holds the wires it reads
    /// its bytes over, and a read over the same wires gets the copy's byte instead of
    /// its own. The cartridge and work memory share wires on the first model; on the
    /// colour model work memory has its own, and video memory has on both.
    fn peek_in_dma(&self, addr: u16) -> u8 {
        let wires = |a: u16| match a >> 13 {
            4 => 1,
            6 | 7 if self.cgb => 2,
            _ => 0,
        };
        let last = self.dma_src + (self.dma_pos as u16).wrapping_sub(1);
        match addr {
            0x8000..=0x9FFF if self.ppu.vram_rlock => 0xFF,
            0xFE00..=0xFE9F => 0xFF,
            0xFEA0..=0xFFFF => self.peek_raw(addr),
            _ if self.dma_pos == 0 => self.peek_raw(addr),
            // The colour model's work memory answers a copy from the cartridge with
            // the byte at its own address in the copy's bank.
            0xC000..=0xFDFF if self.cgb && wires(last) == 0 => {
                self.peek_raw(last & 0x1000 | addr & 0xFFF | 0xC000)
            }
            _ if wires(addr) == wires(last) => self.peek_raw(last),
            _ => self.peek_raw(addr),
        }
    }

    fn peek_raw(&self, addr: u16) -> u8 {
        match addr >> 12 {
            0x0..=0x3 => self.cart.rom[self.cart.off0 + addr as usize],
            0x4..=0x7 => self.cart.rom[self.cart.off1 + (addr as usize - 0x4000)],
            0x8 | 0x9 => self.ppu.vram[self.ppu.vbk as usize * 0x2000 + (addr as usize & 0x1FFF)],
            0xA | 0xB => self.cart.ram_read(addr),
            0xC..=0xE => self.wram[self.wram_at(addr)],
            _ => match addr {
                0xF000..=0xFDFF => self.wram[self.wram_at(addr)],
                0xFE00..=0xFE9F => self.ppu.oam[addr as usize - 0xFE00],
                0xFEA0..=0xFEFF => 0xFF,
                0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80],
                0xFFFF => self.ie,
                _ => self.io_read(addr),
            },
        }
    }

    pub(crate) fn poke(&mut self, addr: u16, v: u8) {
        match addr >> 12 {
            0x0..=0x7 => self.cart.control(addr, v),
            0x8 | 0x9 => {
                if !self.ppu.vram_wlock {
                    self.ppu.vram[self.ppu.vbk as usize * 0x2000 + (addr as usize & 0x1FFF)] = v
                }
            }
            0xA | 0xB => self.cart.ram_write(addr, v),
            0xC..=0xE => {
                let at = self.wram_at(addr);
                self.wram[at] = v;
            }
            _ => match addr {
                0xF000..=0xFDFF => {
                    let at = self.wram_at(addr);
                    self.wram[at] = v;
                }
                0xFE00..=0xFE9F => {
                    if !self.dma_busy && !self.ppu.oam_wlock {
                        self.ppu.oam[addr as usize - 0xFE00] = v
                    }
                }
                0xFEA0..=0xFEFF => {}
                0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80] = v,
                0xFFFF => self.ie = v,
                _ => self.io_write(addr, v),
            },
        }
    }

    fn io_read(&self, addr: u16) -> u8 {
        match addr {
            0xFF00 => {
                let mut low = 0;
                if self.p1 & 0x10 == 0 {
                    low |= self.buttons & 0xF;
                }
                if self.p1 & 0x20 == 0 {
                    low |= self.buttons >> 4;
                }
                0xC0 | self.p1 | !low & 0xF
            }
            0xFF01 => self.sb,
            0xFF02 => self.sc | if self.cgb { 0x7C } else { 0x7E },
            0xFF04 => (self.div >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            0xFF07 => self.tac | 0xF8,
            0xFF0F => self.iflag | 0xE0,
            0xFF10..=0xFF3F => self.apu.read(addr),
            0xFF46 => self.dma,
            0xFF40..=0xFF4B => self.ppu.read(addr),
            _ if !self.hw_cgb => 0xFF,
            // These few are there in a colour console whatever the cartridge.
            0xFF72 | 0xFF73 => self.misc[addr as usize - 0xFF72],
            0xFF75 => self.misc[3] | 0x8F,
            0xFF76 | 0xFF77 => self.apu.pcm(addr),
            0xFF4F | 0xFF68 | 0xFF6A | 0xFF6C => self.ppu.read(addr),
            _ if !self.cgb => 0xFF,
            0xFF4D => u8::from(self.double) << 7 | u8::from(self.key1) | 0x7E,
            0xFF51..=0xFF54 => 0xFF,
            0xFF55 => u8::from(!self.hdma_on) << 7 | self.hdma_len,
            0xFF56 => 0x3E,
            0xFF70 => self.wram_bank as u8 | 0xF8,
            0xFF74 => self.misc[2],
            _ => self.ppu.read(addr),
        }
    }

    fn io_write(&mut self, addr: u16, v: u8) {
        self.busy = true;
        match addr {
            0xFF00 => self.p1 = v & 0x30,
            0xFF01 => self.sb = v,
            0xFF02 => {
                self.sc = v & 0x83;
                if v & 0x81 == 0x81 {
                    if let Some(out) = &mut self.serial_out {
                        out.push(self.sb);
                    }
                    self.serial_left = 8;
                }
            }
            0xFF04 => self.reset_div(),
            0xFF05 => {
                if !self.tima_reloaded {
                    self.tima = v;
                    self.tima_reload = false;
                }
            }
            0xFF06 => {
                self.tma = v;
                if self.tima_reloaded {
                    self.tima = v;
                }
            }
            0xFF07 => {
                let was = self.tac & 4 != 0 && self.div & self.timer_bit() != 0;
                self.tac = v & 7;
                let is = self.tac & 4 != 0 && self.div & self.timer_bit() != 0;
                if was && !is {
                    self.inc_tima();
                }
            }
            0xFF0F => self.iflag = v & 0x1F,
            0xFF10..=0xFF3F => {
                self.apu_sync(self.div);
                self.apu.write(addr, v, self.div & (self.seq_mask + 1) != 0);
            }
            0xFF46 => {
                self.dma = v;
                self.dma_wait = 2;
            }
            0xFF40..=0xFF4B => self.ppu.write(addr, v, &mut self.iflag),
            _ if !self.hw_cgb => {}
            0xFF72 | 0xFF73 | 0xFF75 => self.misc[addr as usize - 0xFF72] = v,
            0xFF68 | 0xFF6A => self.ppu.write(addr, v, &mut self.iflag),
            _ if !self.cgb => {}
            0xFF4D => self.key1 = v & 1 != 0,
            0xFF51..=0xFF54 => self.hdma[addr as usize - 0xFF51] = v,
            0xFF55 => {
                self.hdma_len = v & 0x7F;
                if self.hdma_on && v & 0x80 == 0 {
                    // A line-by-line copy is stopped where it stands.
                    self.hdma_on = false;
                    return;
                }
                if v & 0x80 == 0 {
                    // All at once: the processor waits while it runs.
                    loop {
                        self.hdma_block();
                        if self.hdma_len == 0x7F {
                            break;
                        }
                    }
                    self.hdma_on = false;
                } else {
                    self.hdma_on = true;
                    if !self.ppu.lcd_on() || self.ppu.mode() == 0 {
                        self.hdma_block();
                    }
                }
            }
            0xFF70 => self.wram_bank = (v as usize & 7).max(1),
            0xFF74 => self.misc[2] = v,
            _ => self.ppu.write(addr, v, &mut self.iflag),
        }
    }

    /// Copy sixteen bytes into video memory and move the copy's addresses on.
    fn hdma_block(&mut self) {
        let src = u16::from_be_bytes([self.hdma[0], self.hdma[1]]) & 0xFFF0;
        let dst = u16::from_be_bytes([self.hdma[2], self.hdma[3]]) & 0x1FF0;
        let bank = self.ppu.vbk as usize * 0x2000;
        for i in 0..16 {
            let v = self.peek(src.wrapping_add(i));
            self.ppu.vram[bank + ((dst + i) as usize & 0x1FFF)] = v;
        }
        [self.hdma[0], self.hdma[1]] = src.wrapping_add(16).to_be_bytes();
        [self.hdma[2], self.hdma[3]] = (dst + 16).to_be_bytes();
        if self.hdma_len == 0 {
            self.hdma_len = 0x7F;
            self.hdma_on = false;
        } else {
            self.hdma_len = self.hdma_len.wrapping_sub(1) & 0x7F;
        }
        // Sixteen bytes take 32 dots, whatever the processor's speed.
        self.stall += if self.double { 16 } else { 8 };
    }

    pub fn save(&mut self, w: &mut Writer) {
        self.apu_sync(self.div);
        self.cart.save(w);
        self.ppu.save(w);
        w.bytes(&self.wram);
        w.bytes(&self.hram);
        self.apu.save(w);
        w.bytes(&self.hdma);
        w.bytes(&self.misc);
        for v in [
            self.wram_bank as u8,
            self.ie,
            self.iflag,
            self.tima,
            self.tma,
            self.tac,
            self.p1,
            self.sb,
            self.sc,
        ] {
            w.u8(v);
        }
        w.u8(self.hdma_len);
        w.u8(self.dma);
        w.u16(self.div);
        w.u32(self.serial_left);
        w.u8(u8::from(self.tima_reload)
            | u8::from(self.key1) << 1
            | u8::from(self.double) << 2
            | u8::from(self.hdma_on) << 3
            | u8::from(self.tima_reloaded) << 4
            | u8::from(self.dma_on) << 5
            | u8::from(self.dma_busy) << 6
            | u8::from(self.seq_late) << 7);
        w.u16(self.dma_src);
        w.u8(self.dma_pos);
        w.u8(self.dma_wait);
        w.u32(self.stall);
        w.u32(self.pause);
        w.u8(self.div_hold);
    }

    pub fn load(&mut self, r: &mut Reader, layout: Layout) -> Result<(), StateError> {
        let old = layout == Layout::First;
        self.cart.load(r)?;
        match layout {
            Layout::First => self.ppu.load_v1(r)?,
            Layout::Early => self.ppu.load(r, false)?,
            Layout::Current => self.ppu.load(r, true)?,
        }
        r.bytes(&mut self.wram)?;
        r.bytes(&mut self.hram)?;
        match layout {
            Layout::First => self.apu.load_registers(r)?,
            Layout::Early => self.apu.load_early(r)?,
            Layout::Current => self.apu.load(r)?,
        }
        r.bytes(&mut self.hdma)?;
        r.bytes(&mut self.misc)?;
        self.wram_bank = (r.u8()? as usize & 7).max(1);
        self.ie = r.u8()?;
        self.iflag = r.u8()? & 0x1F;
        self.tima = r.u8()?;
        self.tma = r.u8()?;
        self.tac = r.u8()? & 7;
        self.p1 = r.u8()? & 0x30;
        self.sb = r.u8()?;
        self.sc = r.u8()? & 0x83;
        self.hdma_len = r.u8()? & 0x7F;
        self.dma = r.u8()?;
        self.div = r.u16()?;
        self.serial_left = r.u32()?.min(8);
        let bits = r.u8()?;
        self.tima_reload = bits & 1 != 0;
        self.key1 = bits & 2 != 0;
        self.double = bits & 4 != 0 && self.cgb;
        self.ppu.double = self.double;
        self.ppu.fast = self.double;
        self.hdma_on = bits & 8 != 0 && self.cgb;
        self.seq_mask = if self.double { 0x1FFF } else { 0x0FFF };
        self.apu.set_double(self.double);
        self.apu_div = self.div;
        self.busy = true;
        if old {
            self.stall = 0;
            self.seq_late = false;
            self.pause = 0;
            self.div_hold = 0;
            self.tima_reloaded = false;
            self.dma_on = false;
            self.dma_busy = false;
            self.dma_wait = 0;
            return Ok(());
        }
        self.tima_reloaded = bits & 0x10 != 0;
        self.dma_on = bits & 0x20 != 0;
        self.dma_busy = bits & 0x40 != 0;
        self.seq_late = bits & 0x80 != 0;
        self.dma_src = r.u16()?;
        self.dma_pos = r.u8()?;
        self.dma_wait = r.u8()?.min(2);
        self.stall = r.u32()?.min(0x1000);
        if layout == Layout::Early {
            self.pause = 0;
            self.div_hold = 0;
        } else {
            self.pause = r.u32()?.min(SWITCH_PAUSE);
            self.div_hold = r.u8()?.min(2);
        }
        self.busy = true;
        // A finished copy rests at the end of object memory; a running one is short of it.
        if self.dma_pos > 0xA0 || (self.dma_on && self.dma_pos == 0xA0) || self.dma_src > 0xDF00 {
            return Err(StateError::Damaged);
        }
        Ok(())
    }
}
