//! The ARM7TDMI: the Game Boy Advance's processor, run one instruction at a time.
//!
//! The registers are kept as the program sees them: while an instruction runs, `r[15]` reads
//! as its address plus two instructions (8 in ARM state, 4 in Thumb), as on the chip. The
//! next instruction to run is at `next`; writing `r[15]` goes through [`Cpu::jump`].
//!
//! The pipeline is there too: the two instructions after the one running are already
//! fetched, so a program that rewrites them does not change what runs, as on the console
//! (some games count on it). A jump empties it, and it fills again from the new place.

use crate::bus::Bus;
use crate::snap::Snap;

pub const MODE_USR: u32 = 0x10;
pub const MODE_FIQ: u32 = 0x11;
pub const MODE_IRQ: u32 = 0x12;
pub const MODE_SVC: u32 = 0x13;
pub const MODE_ABT: u32 = 0x17;
pub const MODE_UND: u32 = 0x1B;
pub const MODE_SYS: u32 = 0x1F;

pub const N: u32 = 1 << 31;
pub const Z: u32 = 1 << 30;
pub const C: u32 = 1 << 29;
pub const V: u32 = 1 << 28;
pub const I: u32 = 1 << 7;
pub const T: u32 = 1 << 5;

/// Which bank of registers a mode uses: user and system share one.
fn bank(mode: u32) -> usize {
    match mode {
        MODE_FIQ => 1,
        MODE_IRQ => 2,
        MODE_SVC => 3,
        MODE_ABT => 4,
        MODE_UND => 5,
        _ => 0,
    }
}

/// Laid out as C would, so that recompiled code finds the registers where it expects:
/// `r` first, then `cpsr`.
#[repr(C)]
#[derive(Clone)]
pub struct Cpu {
    pub r: [u32; 16],
    pub cpsr: u32,
    pub spsr: u32,
    /// Where the next instruction is fetched from.
    pub next: u32,
    /// r8 to r12 of FIQ mode and of every other mode, whichever is not in `r` now.
    fiq_hi: [u32; 5],
    usr_hi: [u32; 5],
    /// r13 and r14 of each bank, and its saved status (none for user and system).
    sp_lr: [[u32; 2]; 6],
    spsrs: [u32; 6],
    /// A software interrupt the BIOS stands in for: its number, to be done by the caller.
    pub swi: Option<u8>,
    /// The two instructions fetched after the one running.
    pub pipe: [u32; 2],
    /// A jump emptied the pipeline: it fills before the next instruction.
    pub flushed: bool,
}

impl Default for Cpu {
    fn default() -> Cpu {
        Cpu::new()
    }
}

impl Cpu {
    /// As the BIOS leaves it after the start-up screen: system mode, the stacks where the
    /// BIOS puts them, about to run the cartridge.
    pub fn new() -> Cpu {
        let mut c = Cpu {
            r: [0; 16],
            cpsr: MODE_SYS,
            spsr: 0,
            next: 0x0800_0000,
            fiq_hi: [0; 5],
            usr_hi: [0; 5],
            sp_lr: [[0; 2]; 6],
            spsrs: [0; 6],
            swi: None,
            pipe: [0; 2],
            flushed: true,
        };
        c.sp_lr[bank(MODE_SVC)][0] = 0x0300_7FE0;
        c.sp_lr[bank(MODE_IRQ)][0] = 0x0300_7FA0;
        c.r[13] = 0x0300_7F00;
        c.r[15] = 0x0800_0008;
        c
    }

    pub fn thumb(&self) -> bool {
        self.cpsr & T != 0
    }

    pub fn mode(&self) -> u32 {
        self.cpsr & 0x1F
    }

    /// The two instructions after `next` fetched again, as they are in memory now, the time
    /// they take not counted: for when the interpreter goes on from where recompiled code
    /// left off (which keeps no pipeline), so it runs what is there and not what it last
    /// fetched itself.
    pub fn resync(&mut self, bus: &Bus) {
        let pc = self.next;
        self.pipe = if self.thumb() {
            [bus.peek16(pc) as u32, bus.peek16(pc.wrapping_add(2)) as u32]
        } else {
            [bus.peek32(pc), bus.peek32(pc.wrapping_add(4))]
        };
    }

    /// Go on from `addr`: in Thumb state on a halfword, in ARM on a word.
    #[inline]
    pub fn jump(&mut self, addr: u32) {
        self.next = if self.thumb() { addr & !1 } else { addr & !3 };
        self.r[15] = self.next;
        self.flushed = true;
    }

    /// Switch to `mode`, swapping in its registers.
    pub fn set_mode(&mut self, mode: u32) {
        let old = self.mode();
        if old == mode {
            self.cpsr = (self.cpsr & !0x1F) | mode;
            return;
        }
        let (ob, nb) = (bank(old), bank(mode));
        if ob != nb {
            self.sp_lr[ob] = [self.r[13], self.r[14]];
            self.spsrs[ob] = self.spsr;
            [self.r[13], self.r[14]] = self.sp_lr[nb];
            self.spsr = self.spsrs[nb];
        }
        if (old == MODE_FIQ) != (mode == MODE_FIQ) {
            let hi: [u32; 5] = self.r[8..13].try_into().unwrap();
            if old == MODE_FIQ {
                self.fiq_hi = hi;
                self.r[8..13].copy_from_slice(&self.usr_hi);
            } else {
                self.usr_hi = hi;
                self.r[8..13].copy_from_slice(&self.fiq_hi);
            }
        }
        self.cpsr = (self.cpsr & !0x1F) | mode;
    }

    /// The whole status register at once, the mode with it.
    pub fn set_cpsr(&mut self, v: u32) {
        self.set_mode(v & 0x1F);
        self.cpsr = v;
    }

    /// Whether the mode has a saved status register.
    fn has_spsr(&self) -> bool {
        !matches!(self.mode(), MODE_USR | MODE_SYS)
    }

    /// Take an exception: to `vector`, in `mode`, interrupts off, returning to `ret`.
    fn exception(&mut self, vector: u32, mode: u32, ret: u32) {
        let old = self.cpsr;
        self.set_mode(mode);
        self.spsr = old;
        self.r[14] = ret;
        self.cpsr = (self.cpsr & !T) | I;
        self.jump(vector);
    }

    /// An interrupt, if they are on: the bus asks for it between instructions.
    pub fn irq(&mut self) -> bool {
        if self.cpsr & I != 0 {
            return false;
        }
        let ret = self.next.wrapping_add(4);
        self.exception(0x18, MODE_IRQ, ret);
        true
    }

    /// Fill the pipeline at the place jumped to.
    #[inline]
    pub fn fill(&mut self, bus: &mut Bus) {
        let pc = self.next;
        bus.refill = true;
        self.pipe = if self.thumb() {
            [
                bus.fetch16(pc) as u32,
                bus.fetch16(pc.wrapping_add(2)) as u32,
            ]
        } else {
            [bus.fetch32(pc), bus.fetch32(pc.wrapping_add(4))]
        };
        self.flushed = false;
    }

    /// Run one instruction. One that jumps fills the pipeline again before it is over:
    /// nothing (an interrupt) comes between the two.
    #[inline]
    pub fn step(&mut self, bus: &mut Bus) {
        bus.step_at = bus.cycles;
        if self.flushed {
            self.fill(bus);
        }
        let pc = self.next;
        if self.thumb() {
            let op = self.pipe[0] as u16;
            self.pipe[0] = self.pipe[1];
            self.next = pc.wrapping_add(2);
            self.r[15] = pc.wrapping_add(4);
            self.pipe[1] = bus.fetch16(self.r[15]) as u32;
            bus.prefetch = self.r[15];
            bus.prefetch_thumb = true;
            self.thumb_op(bus, op);
        } else {
            let op = self.pipe[0];
            self.pipe[0] = self.pipe[1];
            self.next = pc.wrapping_add(4);
            self.r[15] = pc.wrapping_add(8);
            self.pipe[1] = bus.fetch32(self.r[15]);
            bus.prefetch = self.r[15];
            bus.prefetch_thumb = false;
            if self.cond(op >> 28) {
                self.arm_op(bus, op);
            }
        }
        if self.flushed && self.swi.is_none() {
            self.fill(bus);
        }
    }

    #[inline]
    pub fn cond(&self, c: u32) -> bool {
        let f = self.cpsr;
        let (n, z, c_, v) = (f & N != 0, f & Z != 0, f & C != 0, f & V != 0);
        match c {
            0x0 => z,
            0x1 => !z,
            0x2 => c_,
            0x3 => !c_,
            0x4 => n,
            0x5 => !n,
            0x6 => v,
            0x7 => !v,
            0x8 => c_ && !z,
            0x9 => !c_ || z,
            0xA => n == v,
            0xB => n != v,
            0xC => !z && n == v,
            0xD => z || n != v,
            0xE => true,
            _ => false,
        }
    }

    #[inline]
    fn set_nz(&mut self, v: u32) {
        self.cpsr = (self.cpsr & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }

    #[inline]
    fn set_c(&mut self, c: bool) {
        self.cpsr = (self.cpsr & !C) | if c { C } else { 0 };
    }

    #[inline]
    fn set_v(&mut self, v: bool) {
        self.cpsr = (self.cpsr & !V) | if v { V } else { 0 };
    }

    fn carry(&self) -> bool {
        self.cpsr & C != 0
    }

    /// `a + b + carry`, setting the flags if `s`.
    #[inline]
    fn add(&mut self, a: u32, b: u32, carry: bool, s: bool) -> u32 {
        let wide = a as u64 + b as u64 + carry as u64;
        let r = wide as u32;
        if s {
            self.set_nz(r);
            self.set_c(wide > 0xFFFF_FFFF);
            self.set_v((!(a ^ b) & (a ^ r)) >> 31 != 0);
        }
        r
    }

    /// `a - b - !carry`, setting the flags if `s`.
    #[inline]
    fn sub(&mut self, a: u32, b: u32, carry: bool, s: bool) -> u32 {
        self.add(a, !b, carry, s)
    }

    /// A barrel shift by a constant (`imm`): the value and the carry out.
    #[inline]
    fn shift_imm(&self, kind: u32, v: u32, n: u32) -> (u32, bool) {
        let c = self.carry();
        match (kind, n) {
            (0, 0) => (v, c),
            (0, n) => (v << n, (v >> (32 - n)) & 1 != 0),
            (1, 0) => (0, v >> 31 != 0),
            (1, n) => (v >> n, (v >> (n - 1)) & 1 != 0),
            (2, 0) => (((v as i32) >> 31) as u32, v >> 31 != 0),
            (2, n) => (((v as i32) >> n) as u32, (v >> (n - 1)) & 1 != 0),
            (_, 0) => (((c as u32) << 31) | (v >> 1), v & 1 != 0),
            (_, n) => (v.rotate_right(n), (v >> (n - 1)) & 1 != 0),
        }
    }

    /// A barrel shift by a register's bottom byte.
    #[inline]
    fn shift_reg(&self, kind: u32, v: u32, n: u32) -> (u32, bool) {
        let c = self.carry();
        if n == 0 {
            return (v, c);
        }
        match kind {
            0 => match n {
                1..=31 => (v << n, (v >> (32 - n)) & 1 != 0),
                32 => (0, v & 1 != 0),
                _ => (0, false),
            },
            1 => match n {
                1..=31 => (v >> n, (v >> (n - 1)) & 1 != 0),
                32 => (0, v >> 31 != 0),
                _ => (0, false),
            },
            2 => match n {
                1..=31 => (((v as i32) >> n) as u32, (v >> (n - 1)) & 1 != 0),
                _ => (((v as i32) >> 31) as u32, v >> 31 != 0),
            },
            _ => {
                let m = n & 31;
                if m == 0 {
                    (v, v >> 31 != 0)
                } else {
                    (v.rotate_right(m), (v >> (m - 1)) & 1 != 0)
                }
            }
        }
    }

    /// Write a register; r15 jumps.
    #[inline]
    fn set(&mut self, n: usize, v: u32) {
        if n == 15 {
            self.jump(v);
        } else {
            self.r[n] = v;
        }
    }

    // ARM state.

    pub(crate) fn arm_op(&mut self, bus: &mut Bus, op: u32) {
        match (op >> 25) & 7 {
            0 => {
                if op & 0x0FFF_FFF0 == 0x012F_FF10 {
                    self.bx(self.r[(op & 15) as usize]);
                } else if op & 0x0FC0_00F0 == 0x0000_0090 {
                    self.mul(bus, op);
                } else if op & 0x0F80_00F0 == 0x0080_0090 {
                    self.mul_long(bus, op);
                } else if op & 0x0FB0_0FF0 == 0x0100_0090 {
                    self.swp(bus, op);
                } else if op & 0x90 == 0x90 {
                    self.halfword(bus, op);
                } else if op & 0x01900000 == 0x0100_0000 {
                    self.psr(op);
                } else {
                    self.data(bus, op);
                }
            }
            1 => {
                if op & 0x01900000 == 0x0100_0000 {
                    self.psr(op);
                } else {
                    self.data(bus, op);
                }
            }
            2 | 3 => {
                if op & 0x0200_0010 == 0x0200_0010 {
                    self.undefined(4);
                } else {
                    self.single(bus, op);
                }
            }
            4 => self.block(bus, op),
            5 => {
                let off = ((op << 8) as i32 >> 6) as u32;
                if op & (1 << 24) != 0 {
                    self.r[14] = self.next;
                }
                let to = self.r[15].wrapping_add(off);
                self.jump(to);
            }
            6 => bus.idle(1),
            _ => {
                if op & (1 << 24) != 0 {
                    self.software_interrupt(((op >> 16) & 0xFF) as u8);
                } else {
                    bus.idle(1);
                }
            }
        }
    }

    fn undefined(&mut self, size: u32) {
        let ret = self.next;
        let _ = size;
        self.exception(0x04, MODE_UND, ret);
    }

    fn software_interrupt(&mut self, n: u8) {
        self.swi = Some(n);
    }

    fn bx(&mut self, to: u32) {
        if to & 1 != 0 {
            self.cpsr |= T;
        } else {
            self.cpsr &= !T;
        }
        self.jump(to);
    }

    fn data(&mut self, bus: &mut Bus, op: u32) {
        let s = op & (1 << 20) != 0;
        let code = (op >> 21) & 15;
        let rn = ((op >> 16) & 15) as usize;
        let rd = ((op >> 12) & 15) as usize;
        let (b, sc, mut a) = if op & (1 << 25) != 0 {
            let rot = ((op >> 8) & 15) * 2;
            let v = (op & 0xFF).rotate_right(rot);
            let c = if rot == 0 { self.carry() } else { v >> 31 != 0 };
            (v, c, self.r[rn])
        } else {
            let rm = (op & 15) as usize;
            let kind = (op >> 5) & 3;
            if op & 0x10 != 0 {
                // By a register: a clock more, and r15 reads one instruction further on.
                bus.idle(1);
                let n = self.r[((op >> 8) & 15) as usize] & 0xFF;
                let mut v = self.r[rm];
                if rm == 15 {
                    v = v.wrapping_add(4);
                }
                let (v, c) = self.shift_reg(kind, v, n);
                let a = if rn == 15 {
                    self.r[15].wrapping_add(4)
                } else {
                    self.r[rn]
                };
                (v, c, a)
            } else {
                let (v, c) = self.shift_imm(kind, self.r[rm], (op >> 7) & 31);
                (v, c, self.r[rn])
            }
        };
        if rn == 15 && op & (1 << 25) == 0 && op & 0x10 == 0 {
            a = self.r[15];
        }
        // With r15 as the result and the flags asked for, the saved status comes back.
        let flags = s && rd != 15;
        let c = self.carry();
        let logic = |cpu: &mut Cpu, r: u32| {
            if flags {
                cpu.set_nz(r);
                cpu.set_c(sc);
            }
            r
        };
        let out = match code {
            0x0 => Some(logic(self, a & b)),
            0x1 => Some(logic(self, a ^ b)),
            0x2 => Some(self.sub(a, b, true, flags)),
            0x3 => Some(self.sub(b, a, true, flags)),
            0x4 => Some(self.add(a, b, false, flags)),
            0x5 => Some(self.add(a, b, c, flags)),
            0x6 => Some(self.sub(a, b, c, flags)),
            0x7 => Some(self.sub(b, a, c, flags)),
            0x8 => {
                logic(self, a & b);
                None
            }
            0x9 => {
                logic(self, a ^ b);
                None
            }
            0xA => {
                self.sub(a, b, true, flags);
                None
            }
            0xB => {
                self.add(a, b, false, flags);
                None
            }
            0xC => Some(logic(self, a | b)),
            0xD => Some(logic(self, b)),
            0xE => Some(logic(self, a & !b)),
            _ => Some(logic(self, !b)),
        };
        if s && rd == 15 {
            if self.has_spsr() {
                let spsr = self.spsr;
                self.set_cpsr(spsr);
            }
            if let Some(v) = out {
                self.jump(v);
            }
            return;
        }
        if let Some(v) = out {
            self.set(rd, v);
        }
    }

    fn psr(&mut self, op: u32) {
        let spsr = op & (1 << 22) != 0;
        if op & (1 << 21) == 0 {
            // MRS
            let rd = ((op >> 12) & 15) as usize;
            self.r[rd] = if spsr {
                if self.has_spsr() {
                    self.spsr
                } else {
                    self.cpsr
                }
            } else {
                self.cpsr
            };
            return;
        }
        let v = if op & (1 << 25) != 0 {
            (op & 0xFF).rotate_right(((op >> 8) & 15) * 2)
        } else {
            self.r[(op & 15) as usize]
        };
        let mut mask = 0u32;
        if op & (1 << 19) != 0 {
            mask |= 0xFF00_0000;
        }
        if op & (1 << 16) != 0 && (spsr || self.mode() != MODE_USR) {
            mask |= 0xFF;
        }
        if spsr {
            if self.has_spsr() {
                self.spsr = (self.spsr & !mask) | (v & mask);
            }
        } else {
            // The state bit is not for MSR to change.
            let mask = mask & !T;
            let new = (self.cpsr & !mask) | (v & mask);
            self.set_cpsr(new);
        }
    }

    fn mul(&mut self, bus: &mut Bus, op: u32) {
        let rd = ((op >> 16) & 15) as usize;
        let rn = ((op >> 12) & 15) as usize;
        let rs = self.r[((op >> 8) & 15) as usize];
        let rm = self.r[(op & 15) as usize];
        let mut r = rm.wrapping_mul(rs);
        bus.idle(mul_clocks(rs, true));
        // After the multiplier's own clocks the next fetch is not sequential.
        bus.nonseq = true;
        if op & (1 << 21) != 0 {
            r = r.wrapping_add(self.r[rn]);
            bus.idle(1);
        }
        if op & (1 << 20) != 0 {
            let acc = if op & (1 << 21) != 0 { self.r[rn] } else { 0 };
            self.set_c(mul_carry(MulKind::Short, rm, rs, acc as u64));
            self.set_nz(r);
        }
        self.r[rd] = r;
    }

    fn mul_long(&mut self, bus: &mut Bus, op: u32) {
        let hi = ((op >> 16) & 15) as usize;
        let lo = ((op >> 12) & 15) as usize;
        let rs = self.r[((op >> 8) & 15) as usize];
        let rm = self.r[(op & 15) as usize];
        let signed = op & (1 << 22) != 0;
        let mut r = if signed {
            (rm as i32 as i64).wrapping_mul(rs as i32 as i64) as u64
        } else {
            (rm as u64) * (rs as u64)
        };
        bus.idle(mul_clocks(rs, signed) + 1);
        bus.nonseq = true;
        let mut acc = 0;
        if op & (1 << 21) != 0 {
            acc = ((self.r[hi] as u64) << 32) | self.r[lo] as u64;
            r = r.wrapping_add(acc);
            bus.idle(1);
        }
        self.r[lo] = r as u32;
        self.r[hi] = (r >> 32) as u32;
        if op & (1 << 20) != 0 {
            let kind = if signed {
                MulKind::Signed
            } else {
                MulKind::Unsigned
            };
            self.set_c(mul_carry(kind, rm, rs, acc));
            self.cpsr =
                (self.cpsr & !(N | Z)) | ((r >> 32) as u32 & N) | if r == 0 { Z } else { 0 };
        }
    }

    fn swp(&mut self, bus: &mut Bus, op: u32) {
        let rn = self.r[((op >> 16) & 15) as usize];
        let rd = ((op >> 12) & 15) as usize;
        let rm = self.r[(op & 15) as usize];
        if op & (1 << 22) != 0 {
            let v = bus.read8(rn);
            bus.write8(rn, rm as u8);
            self.set(rd, v as u32);
        } else {
            let v = bus.read32(rn).rotate_right((rn & 3) * 8);
            bus.write32(rn, rm);
            self.set(rd, v);
        }
        bus.idle(1);
    }

    fn single(&mut self, bus: &mut Bus, op: u32) {
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let byte = op & (1 << 22) != 0;
        let wb = op & (1 << 21) != 0;
        let load = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 15) as usize;
        let rd = ((op >> 12) & 15) as usize;
        let off = if op & (1 << 25) != 0 {
            self.shift_imm((op >> 5) & 3, self.r[(op & 15) as usize], (op >> 7) & 31)
                .0
        } else {
            op & 0xFFF
        };
        let base = self.r[rn];
        let moved = if up {
            base.wrapping_add(off)
        } else {
            base.wrapping_sub(off)
        };
        let addr = if pre { moved } else { base };
        if load {
            let v = if byte {
                bus.read8(addr) as u32
            } else {
                bus.read32(addr).rotate_right((addr & 3) * 8)
            };
            bus.idle(1);
            if !pre || wb {
                self.set(rn, moved);
            }
            self.set(rd, v);
        } else {
            let v = if rd == 15 {
                self.r[15].wrapping_add(4)
            } else {
                self.r[rd]
            };
            if byte {
                bus.write8(addr, v as u8);
            } else {
                bus.write32(addr, v);
            }
            if !pre || wb {
                self.set(rn, moved);
            }
        }
    }

    fn halfword(&mut self, bus: &mut Bus, op: u32) {
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let wb = op & (1 << 21) != 0;
        let load = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 15) as usize;
        let rd = ((op >> 12) & 15) as usize;
        let off = if op & (1 << 22) != 0 {
            ((op >> 4) & 0xF0) | (op & 15)
        } else {
            self.r[(op & 15) as usize]
        };
        let base = self.r[rn];
        let moved = if up {
            base.wrapping_add(off)
        } else {
            base.wrapping_sub(off)
        };
        let addr = if pre { moved } else { base };
        let kind = (op >> 5) & 3;
        if load {
            let v = match kind {
                1 => (bus.read16(addr) as u32).rotate_right((addr & 1) * 8),
                2 => bus.read8(addr) as i8 as u32,
                _ => {
                    if addr & 1 != 0 {
                        bus.read8(addr) as i8 as u32
                    } else {
                        bus.read16(addr) as i16 as u32
                    }
                }
            };
            bus.idle(1);
            if !pre || wb {
                self.set(rn, moved);
            }
            self.set(rd, v);
        } else {
            let v = if rd == 15 {
                self.r[15].wrapping_add(4)
            } else {
                self.r[rd]
            };
            bus.write16(addr, v as u16);
            if !pre || wb {
                self.set(rn, moved);
            }
        }
    }

    fn block(&mut self, bus: &mut Bus, op: u32) {
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let user = op & (1 << 22) != 0;
        let wb = op & (1 << 21) != 0;
        let load = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 15) as usize;
        let mut list = op & 0xFFFF;
        let base = self.r[rn];
        // With no registers, r15 goes and the base moves by sixteen words.
        let (count, empty) = if list == 0 {
            list = 1 << 15;
            (16, true)
        } else {
            (list.count_ones(), false)
        };
        let size = count * 4;
        let (start, end) = if up {
            (base, base.wrapping_add(size))
        } else {
            (base.wrapping_sub(size), base.wrapping_sub(size))
        };
        let mut addr = match (up, pre) {
            (true, true) => start.wrapping_add(4),
            (true, false) => start,
            (false, true) => start,
            (false, false) => start.wrapping_add(4),
        };
        let _ = empty;
        // User-bank transfer: with r15 loaded, the saved status comes back instead.
        let to_user = user && !(load && list & (1 << 15) != 0);
        let old_mode = self.mode();
        if to_user {
            self.set_mode(MODE_USR);
        }
        let first = list.trailing_zeros() as usize;
        if load {
            if wb {
                self.r[rn] = end;
            }
            for i in 0..16 {
                if list & (1 << i) != 0 {
                    let v = bus.read32(addr);
                    addr = addr.wrapping_add(4);
                    if i == 15 {
                        if user && self.has_spsr() {
                            let spsr = self.spsr;
                            self.set_cpsr(spsr);
                        }
                        self.jump(v);
                    } else {
                        self.r[i] = v;
                    }
                }
            }
            bus.idle(1);
        } else {
            for i in 0..16 {
                if list & (1 << i) != 0 {
                    let v = if i == 15 {
                        self.r[15].wrapping_add(4)
                    } else if i == rn && i != first && wb {
                        end
                    } else {
                        self.r[i]
                    };
                    bus.write32(addr, v);
                    addr = addr.wrapping_add(4);
                }
            }
            if wb {
                self.r[rn] = end;
            }
        }
        if to_user {
            self.set_mode(old_mode);
        }
    }

    // Thumb state.

    pub(crate) fn thumb_op(&mut self, bus: &mut Bus, op: u16) {
        let op = op as u32;
        match op >> 11 {
            0..=2 => {
                // Move a shifted register.
                let kind = op >> 11;
                let rs = self.r[((op >> 3) & 7) as usize];
                let (v, c) = self.shift_imm(kind, rs, (op >> 6) & 31);
                self.r[(op & 7) as usize] = v;
                self.set_nz(v);
                self.set_c(c);
            }
            3 => {
                let a = self.r[((op >> 3) & 7) as usize];
                let b = if op & (1 << 10) != 0 {
                    (op >> 6) & 7
                } else {
                    self.r[((op >> 6) & 7) as usize]
                };
                let v = if op & (1 << 9) != 0 {
                    self.sub(a, b, true, true)
                } else {
                    self.add(a, b, false, true)
                };
                self.r[(op & 7) as usize] = v;
            }
            4..=7 => {
                let rd = ((op >> 8) & 7) as usize;
                let imm = op & 0xFF;
                match (op >> 11) & 3 {
                    0 => {
                        self.r[rd] = imm;
                        self.set_nz(imm);
                    }
                    1 => {
                        self.sub(self.r[rd], imm, true, true);
                    }
                    2 => self.r[rd] = self.add(self.r[rd], imm, false, true),
                    _ => self.r[rd] = self.sub(self.r[rd], imm, true, true),
                }
            }
            8 => {
                if op & (1 << 10) == 0 {
                    self.thumb_alu(bus, op);
                } else {
                    self.thumb_hi(op);
                }
            }
            9 => {
                let addr = (self.r[15] & !2).wrapping_add((op & 0xFF) * 4);
                self.r[((op >> 8) & 7) as usize] = bus.read32(addr);
                bus.idle(1);
            }
            10 | 11 => {
                let addr =
                    self.r[((op >> 3) & 7) as usize].wrapping_add(self.r[((op >> 6) & 7) as usize]);
                let rd = (op & 7) as usize;
                match (op >> 9) & 7 {
                    0 => bus.write32(addr, self.r[rd]),
                    1 => bus.write16(addr, self.r[rd] as u16),
                    2 => bus.write8(addr, self.r[rd] as u8),
                    3 => {
                        self.r[rd] = bus.read8(addr) as i8 as u32;
                        bus.idle(1);
                    }
                    4 => {
                        self.r[rd] = bus.read32(addr).rotate_right((addr & 3) * 8);
                        bus.idle(1);
                    }
                    5 => {
                        self.r[rd] = (bus.read16(addr) as u32).rotate_right((addr & 1) * 8);
                        bus.idle(1);
                    }
                    6 => {
                        self.r[rd] = bus.read8(addr) as u32;
                        bus.idle(1);
                    }
                    _ => {
                        self.r[rd] = if addr & 1 != 0 {
                            bus.read8(addr) as i8 as u32
                        } else {
                            bus.read16(addr) as i16 as u32
                        };
                        bus.idle(1);
                    }
                }
            }
            12..=15 => {
                let byte = op & (1 << 12) != 0;
                let off = ((op >> 6) & 31) * if byte { 1 } else { 4 };
                let addr = self.r[((op >> 3) & 7) as usize].wrapping_add(off);
                let rd = (op & 7) as usize;
                match (byte, op & (1 << 11) != 0) {
                    (false, false) => bus.write32(addr, self.r[rd]),
                    (false, true) => {
                        self.r[rd] = bus.read32(addr).rotate_right((addr & 3) * 8);
                        bus.idle(1);
                    }
                    (true, false) => bus.write8(addr, self.r[rd] as u8),
                    (true, true) => {
                        self.r[rd] = bus.read8(addr) as u32;
                        bus.idle(1);
                    }
                }
            }
            16 | 17 => {
                let addr = self.r[((op >> 3) & 7) as usize].wrapping_add(((op >> 6) & 31) * 2);
                let rd = (op & 7) as usize;
                if op & (1 << 11) != 0 {
                    self.r[rd] = (bus.read16(addr) as u32).rotate_right((addr & 1) * 8);
                    bus.idle(1);
                } else {
                    bus.write16(addr, self.r[rd] as u16);
                }
            }
            18 | 19 => {
                let addr = self.r[13].wrapping_add((op & 0xFF) * 4);
                let rd = ((op >> 8) & 7) as usize;
                if op & (1 << 11) != 0 {
                    self.r[rd] = bus.read32(addr).rotate_right((addr & 3) * 8);
                    bus.idle(1);
                } else {
                    bus.write32(addr, self.r[rd]);
                }
            }
            20 | 21 => {
                let base = if op & (1 << 11) != 0 {
                    self.r[13]
                } else {
                    self.r[15] & !2
                };
                self.r[((op >> 8) & 7) as usize] = base.wrapping_add((op & 0xFF) * 4);
            }
            22 | 23 => {
                if op & 0x0F00 == 0 {
                    let off = (op & 0x7F) * 4;
                    self.r[13] = if op & 0x80 != 0 {
                        self.r[13].wrapping_sub(off)
                    } else {
                        self.r[13].wrapping_add(off)
                    };
                } else if op & 0x0600 == 0x0400 {
                    self.push_pop(bus, op);
                } else {
                    self.undefined(2);
                }
            }
            24 | 25 => self.thumb_block(bus, op),
            26 | 27 => {
                let cond = (op >> 8) & 15;
                if cond == 15 {
                    self.software_interrupt(op as u8);
                } else if cond == 14 {
                    self.undefined(2);
                } else if self.cond(cond) {
                    let off = ((op & 0xFF) as i8 as i32 * 2) as u32;
                    let to = self.r[15].wrapping_add(off);
                    self.jump(to);
                }
            }
            28 => {
                let off = (((op & 0x7FF) << 21) as i32 >> 20) as u32;
                let to = self.r[15].wrapping_add(off);
                self.jump(to);
            }
            29 => self.undefined(2),
            30 => {
                let off = (((op & 0x7FF) << 21) as i32 >> 9) as u32;
                self.r[14] = self.r[15].wrapping_add(off);
            }
            _ => {
                let to = self.r[14].wrapping_add((op & 0x7FF) << 1);
                self.r[14] = self.next | 1;
                self.jump(to);
            }
        }
    }

    fn thumb_alu(&mut self, bus: &mut Bus, op: u32) {
        let rd = (op & 7) as usize;
        let rs = self.r[((op >> 3) & 7) as usize];
        let d = self.r[rd];
        let c = self.carry();
        let mut shift = |cpu: &mut Cpu, kind: u32| {
            bus.idle(1);
            let (v, c) = cpu.shift_reg(kind, d, rs & 0xFF);
            cpu.set_nz(v);
            cpu.set_c(c);
            cpu.r[rd] = v;
        };
        match (op >> 6) & 15 {
            0x0 => {
                self.r[rd] = d & rs;
                self.set_nz(d & rs);
            }
            0x1 => {
                self.r[rd] = d ^ rs;
                self.set_nz(d ^ rs);
            }
            0x2 => shift(self, 0),
            0x3 => shift(self, 1),
            0x4 => shift(self, 2),
            0x5 => self.r[rd] = self.add(d, rs, c, true),
            0x6 => self.r[rd] = self.sub(d, rs, c, true),
            0x7 => shift(self, 3),
            0x8 => self.set_nz(d & rs),
            0x9 => self.r[rd] = self.sub(0, rs, true, true),
            0xA => {
                self.sub(d, rs, true, true);
            }
            0xB => {
                self.add(d, rs, false, true);
            }
            0xC => {
                self.r[rd] = d | rs;
                self.set_nz(d | rs);
            }
            0xD => {
                let v = d.wrapping_mul(rs);
                bus.idle(mul_clocks(d, true));
                bus.nonseq = true;
                self.r[rd] = v;
                self.set_c(mul_carry(MulKind::Short, rs, d, 0));
                self.set_nz(v);
            }
            0xE => {
                self.r[rd] = d & !rs;
                self.set_nz(d & !rs);
            }
            _ => {
                self.r[rd] = !rs;
                self.set_nz(!rs);
            }
        }
    }

    fn thumb_hi(&mut self, op: u32) {
        let rd = ((op & 7) | ((op >> 4) & 8)) as usize;
        let rs = ((op >> 3) & 15) as usize;
        let v = self.r[rs];
        match (op >> 8) & 3 {
            0 => {
                let r = self.r[rd].wrapping_add(v);
                self.set(rd, r);
            }
            1 => {
                self.sub(self.r[rd], v, true, true);
            }
            2 => self.set(rd, v),
            _ => self.bx(v),
        }
    }

    fn push_pop(&mut self, bus: &mut Bus, op: u32) {
        let extra = op & (1 << 8) != 0;
        let list = op & 0xFF;
        if op & (1 << 11) != 0 {
            // POP
            let mut sp = self.r[13];
            if list == 0 && !extra {
                let v = bus.read32(sp);
                self.r[13] = sp.wrapping_add(0x40);
                self.jump(v);
                return;
            }
            for i in 0..8 {
                if list & (1 << i) != 0 {
                    self.r[i] = bus.read32(sp);
                    sp = sp.wrapping_add(4);
                }
            }
            if extra {
                let v = bus.read32(sp);
                sp = sp.wrapping_add(4);
                self.r[13] = sp;
                self.jump(v);
            } else {
                self.r[13] = sp;
            }
            bus.idle(1);
        } else {
            // PUSH
            if list == 0 && !extra {
                let sp = self.r[13].wrapping_sub(0x40);
                bus.write32(sp, self.r[15].wrapping_add(2));
                self.r[13] = sp;
                return;
            }
            let n = list.count_ones() + extra as u32;
            let mut sp = self.r[13].wrapping_sub(n * 4);
            self.r[13] = sp;
            for i in 0..8 {
                if list & (1 << i) != 0 {
                    bus.write32(sp, self.r[i]);
                    sp = sp.wrapping_add(4);
                }
            }
            if extra {
                bus.write32(sp, self.r[14]);
            }
        }
    }

    fn thumb_block(&mut self, bus: &mut Bus, op: u32) {
        let rb = ((op >> 8) & 7) as usize;
        let list = op & 0xFF;
        let mut addr = self.r[rb];
        if list == 0 {
            if op & (1 << 11) != 0 {
                let v = bus.read32(addr);
                self.r[rb] = addr.wrapping_add(0x40);
                self.jump(v);
            } else {
                bus.write32(addr, self.r[15].wrapping_add(2));
                self.r[rb] = addr.wrapping_add(0x40);
            }
            return;
        }
        let end = addr.wrapping_add(list.count_ones() * 4);
        if op & (1 << 11) != 0 {
            for i in 0..8 {
                if list & (1 << i) != 0 {
                    self.r[i] = bus.read32(addr);
                    addr = addr.wrapping_add(4);
                }
            }
            if list & (1 << rb) == 0 {
                self.r[rb] = end;
            }
            bus.idle(1);
        } else {
            let first = list.trailing_zeros() as usize;
            for i in 0..8 {
                if list & (1 << i) != 0 {
                    let v = if i == rb && i != first {
                        end
                    } else {
                        self.r[i]
                    };
                    bus.write32(addr, v);
                    addr = addr.wrapping_add(4);
                }
            }
            self.r[rb] = end;
        }
    }

    pub fn snap(&mut self, s: &mut Snap) {
        s.u32s(&mut self.r);
        s.u32(&mut self.cpsr);
        s.u32(&mut self.spsr);
        s.u32(&mut self.next);
        s.u32s(&mut self.fiq_hi);
        s.u32s(&mut self.usr_hi);
        for b in &mut self.sp_lr {
            s.u32s(b);
        }
        s.u32s(&mut self.spsrs);
        s.u32s(&mut self.pipe);
        s.bool(&mut self.flushed);
    }
}

/// Which multiply: a 32-bit one, or a long one of signed or unsigned numbers.
#[derive(Clone, Copy, PartialEq)]
pub enum MulKind {
    Short,
    Signed,
    Unsigned,
}

/// The carry flag a multiply that sets the flags leaves. The manual calls it meaningless;
/// it is what the processor's multiplier happens to end with. The multiplier takes its
/// number (`rs`) eight bits a clock, two at a time (Booth's way), adding `rm` or twice it
/// or their negatives through carry-save adders, the number to add to (`acc`) fed in from
/// the start; the flag is the top bit of the carries it is left holding.
///
/// The multiplication carry flag algorithm is zaydlang's and calc84maniac's, found from the
/// processor itself, altered from its original form (made Rust, from NanoBoyAdvance's
/// copy) according to its licence, which follows.
///
/// Copyright (C) 2024 zaydlang, calc84maniac
///
/// This software is provided 'as-is', without any express or implied warranty. In no event
/// will the authors be held liable for any damages arising from the use of this software.
///
/// Permission is granted to anyone to use this software for any purpose, including
/// commercial applications, and to alter it and redistribute it freely, subject to the
/// following restrictions:
///
///   1. The origin of this software must not be misrepresented; you must not claim that you
///      wrote the original software. If you use this software in a product, an
///      acknowledgment in the product documentation would be appreciated but is not
///      required.
///   2. Altered source versions must be plainly marked as such, and must not be
///      misrepresented as being the original software.
///   3. This notice may not be removed or altered from any source distribution.
pub fn mul_carry(kind: MulKind, rm: u32, rs: u32, acc: u64) -> bool {
    let signed = kind != MulKind::Unsigned;
    // Whether the multiplier went all four rounds.
    let full = mul_clocks(rs, signed) == 4;
    match (kind, full) {
        // The carry is the last one Booth's way put in: for an addend taken away, which
        // the last is only when the top two bits are 10.
        (MulKind::Short, true) => rs >> 30 == 2,
        (_, false) => mul_carry_low(rm, rs, acc as u32),
        (_, true) => mul_carry_high(signed, rm, rs, (acc >> 32) as u32),
    }
}

/// The carry of a multiply that ended early: bit 31 of the carries, followed round by round.
fn mul_carry_low(rm: u32, rs: u32, mut acc: u32) -> bool {
    // (The bottom bit set makes taking away turn the upper bits over; it cannot reach the
    // carry.)
    let rm = rm | 1;
    let part = |shift: u32| (((rs << shift) as i32) >> shift) as u32;
    let mut booth = part(31);
    let mut carry = rm.wrapping_mul(booth);
    let mut sum = carry.wrapping_add(acc);
    let mut shift = 29;
    loop {
        // Eight bits of the multiplier, two at a time.
        for _ in 0..4 {
            // The multiplier so far, less what it was: -2 to 2, moved up.
            let next = part(shift);
            let add = rm.wrapping_mul(next.wrapping_sub(booth));
            booth = next;
            acc ^= carry ^ add;
            sum = sum.wrapping_add(add);
            carry = sum.wrapping_sub(acc);
            shift = shift.saturating_sub(2);
        }
        if booth == rs || shift == 0 {
            break;
        }
    }
    carry >> 31 != 0
}

/// The carry of a long multiply that went all four rounds: bit 63 of the carries, which only
/// the last three additions reach.
fn mul_carry_high(signed: bool, rm: u32, rs: u32, acc_hi: u32) -> bool {
    // Both numbers moved down, to have the top of the 64-bit addends in 32 bits.
    let (rm, rs) = if signed {
        (((rm as i32) >> 6) as u32, ((rs as i32) >> 26) as u32)
    } else {
        (rm >> 6, rs >> 26)
    };
    let rm = rm | 1;
    // The multiplier's own sign bits, as its adders are wired (bit 61 of the carries, bits
    // 63 to 60 of the sums, the carries' share added already).
    let carry = !acc_hi & 0x2000_0000;
    let mut acc = acc_hi.wrapping_sub(0x0800_0000);
    let part = |shift: u32| (((rs << shift) as i32) >> shift) as u32;
    let (b0, b1, b2) = (part(27), part(29), part(31));
    // The third addition from the last, then the second: each settles two of those bits.
    let add = rm.wrapping_mul(b1.wrapping_sub(b2));
    acc = acc.wrapping_sub(add & 0x1000_0000);
    let add = rm.wrapping_mul(b0.wrapping_sub(b1));
    acc = acc.wrapping_sub(add & 0x4000_0000);
    // The carry out of bit 61, on into bit 62.
    let mut sum = acc.wrapping_add(add & 0x2000_0000);
    acc = acc.wrapping_sub(carry);
    // The last addition, into bit 62.
    let add = rm.wrapping_mul(rs.wrapping_sub(b0));
    sum = sum.wrapping_add(add & 0x4000_0000);
    (sum ^ acc) >> 31 != 0
}

/// The multiplier adder by adder, as zaydlang's model of it has it (altered from
/// github.com/zaydlang/multiplication-algorithm, Copyright (C) 2024 zaydlang, under the
/// same licence as [`mul_carry`]'s): only the carries are followed, the product being known
/// already. Slow; what [`mul_carry`] is checked against.
#[cfg(test)]
fn mul_carry_model(kind: MulKind, rm: u32, rs: u32, acc: u64) -> bool {
    const M33: u64 = 0x1_FFFF_FFFF;
    let signed = kind != MulKind::Unsigned;
    let wide = |v: u32| {
        if signed {
            (v as i32 as i64 as u64) & 0x3_FFFF_FFFF
        } else {
            v as u64
        }
    };
    let (mut by, rm) = (wide(rs), wide(rm));
    let mut carry = if by & 1 != 0 { !rm } else { 0 };
    let mut sum = acc;
    let mut acc_top = acc >> 34;
    // The carries kept so far, turned right as the low bits are settled.
    let mut kept = ((carry & 1) as u128).rotate_right(1);
    sum >>= 1;
    carry >>= 1;
    let mut rounds = 0;
    loop {
        let (mut low_sum, mut low_carry) = (0, 0);
        for i in 0..4 {
            sum &= M33;
            carry &= M33;
            // Two bits of the multiplier and the one below: add nothing, rm, twice rm, or
            // take one of them away (its complement added, with a carry in).
            let (add, one) = match (by >> (2 * i)) & 7 {
                1 | 2 => (rm, 0),
                3 => (rm.wrapping_mul(2), 0),
                4 => (!rm.wrapping_mul(2), 1),
                5 | 6 => (!rm, 1),
                _ => (0, 0),
            };
            let add = add & 0x3_FFFF_FFFF;
            let b = add & M33;
            let mut s = sum ^ b ^ carry;
            let mut c = ((sum & b) | (b & carry) | (carry & sum)) << 1 | one;
            // The two lowest bits are settled: nothing later reaches them.
            low_sum |= (s & 3) << (2 * i);
            low_carry |= (c & 3) << (2 * i);
            s >>= 2;
            c >>= 2;
            // The sign's bits, and the top of the number to add to, two bits a time.
            let top = (acc_top & 1) + (!(carry >> 32) & 1) + (!(add >> 33) & 1);
            s |= top << 31;
            c |= (!(acc_top >> 1) & 1) << 32;
            acc_top >>= 2;
            (sum, carry) = (s, c);
        }
        sum = low_sum | sum << 8;
        carry = low_carry | carry << 8;
        kept |= (carry & 0xFF) as u128;
        sum >>= 8;
        carry >>= 8;
        kept = kept.rotate_right(8);
        // (The multiplier is 33 bits wide where it shifts.)
        by = ((((by | if by >> 32 & 1 != 0 { !M33 } else { 0 }) as i64) >> 8) as u64) & M33;
        rounds += 1;
        if by == 0 || (signed && by == M33) {
            break;
        }
    }
    kept |= carry as u128;
    let kept = kept.rotate_right([23, 15, 7, 31][rounds - 1]);
    let top = (kept >> 64) as u64;
    if kind == MulKind::Short && rounds == 4 {
        top >> 31 & 1 != 0
    } else {
        top >> 63 != 0
    }
}

/// The extra clocks a multiply takes for its multiplier `rs`: fewer for a small one.
fn mul_clocks(rs: u32, signed: bool) -> u64 {
    let m = if signed && rs >> 31 != 0 { !rs } else { rs };
    if m >> 8 == 0 {
        1
    } else if m >> 16 == 0 {
        2
    } else if m >> 24 == 0 {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quick way to the multiplier's carry and the model of the multiplier agree.
    #[test]
    fn the_multiply_carry_is_the_models() {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        // Numbers of every length, both signs.
        let pick = |r: u64| {
            let v = (r >> 32) as u32;
            match r & 7 {
                0 => v & 0xFF,
                1 => v & 0xFFFF,
                2 => v & 0xFF_FFFF,
                3 => v | 0xFFFF_FF00,
                4 => v | 0xFFFF_0000,
                5 => v | 0xFF00_0000,
                _ => v,
            }
        };
        for i in 0..300_000 {
            let kind = [MulKind::Short, MulKind::Signed, MulKind::Unsigned][i % 3];
            let (rm, rs) = (pick(next()), pick(next()));
            let mut acc = if next() & 1 == 0 {
                0
            } else {
                (pick(next()) as u64) << 32 | pick(next()) as u64
            };
            if kind == MulKind::Short {
                acc &= 0xFFFF_FFFF;
            }
            let (quick, model) = (
                mul_carry(kind, rm, rs, acc),
                mul_carry_model(kind, rm, rs, acc),
            );
            assert_eq!(quick, model, "{:?} {rm:08x} * {rs:08x} + {acc:016x}", i % 3);
        }
    }
}
