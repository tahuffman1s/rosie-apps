//! The processor (Sharp LR35902). Every memory access takes one machine cycle on the bus,
//! and instructions with idle cycles tick the bus for them, so timers and the picture run in
//! step with the program.

use super::bus::Bus;
use super::cart::Cart;
use super::state::{Reader, StateError, Writer};
use super::Model;

const Z: u8 = 0x80;
const N: u8 = 0x40;
const H: u8 = 0x20;
const C: u8 = 0x10;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
    pub ime: bool,
    /// EI was the last instruction: interrupts are on after the one that follows it.
    ei: u8,
    pub halted: bool,
    /// HALT with interrupts off and one pending: the next opcode byte is read twice.
    halt_bug: bool,
    /// The cycle after HALT has not run yet.
    halt_first: bool,
    /// `LD B,B` was executed: how test programs say they have finished. Not part of a
    /// saved state.
    pub marker: bool,
}

impl Cpu {
    /// The registers as the boot program of each console leaves them.
    pub fn new(model: Model, cart: &Cart) -> Cpu {
        let mut c = Cpu {
            sp: 0xFFFE,
            pc: 0x0100,
            ..Cpu::default()
        };
        let regs: [u8; 8] = match model {
            Model::Dmg0 => [0x01, 0x00, 0xFF, 0x13, 0x00, 0xC1, 0x84, 0x03],
            Model::Dmg => [0x01, 0xB0, 0x00, 0x13, 0x00, 0xD8, 0x01, 0x4D],
            Model::Mgb => [0xFF, 0xB0, 0x00, 0x13, 0x00, 0xD8, 0x01, 0x4D],
            Model::Sgb => [0x01, 0x00, 0x00, 0x14, 0x00, 0x00, 0xC0, 0x60],
            Model::Sgb2 => [0xFF, 0x00, 0x00, 0x14, 0x00, 0x00, 0xC0, 0x60],
            Model::Cgb0 | Model::CgbC | Model::Cgb | Model::Agb => {
                let mut r = if cart.cgb {
                    [0x11, 0x80, 0x00, 0x00, 0xFF, 0x56, 0x00, 0x0D]
                } else {
                    // For a plain cartridge the colour console's boot program picks
                    // colours by the sum of the title of Nintendo's own games, and
                    // leaves that work in the registers.
                    let old = cart.rom[0x14B];
                    let nintendo = old == 0x01 || (old == 0x33 && cart.rom[0x144..0x146] == *b"01");
                    let sum = if nintendo {
                        cart.rom[0x134..0x144]
                            .iter()
                            .fold(0u8, |a, b| a.wrapping_add(*b))
                    } else {
                        0
                    };
                    let hl: u16 = if sum == 0x43 || sum == 0x58 {
                        0x991A
                    } else {
                        0x007C
                    };
                    [0x11, 0x80, sum, 0x00, 0x00, 0x08, (hl >> 8) as u8, hl as u8]
                };
                if model == Model::Agb {
                    // The Advance adds one to B on its way out, which is how programs
                    // tell it apart.
                    r[2] = r[2].wrapping_add(1);
                    r[1] = if r[2] == 0 { Z } else { 0 } | if r[2] & 0xF == 0 { H } else { 0 };
                }
                r
            }
        };
        [c.a, c.f, c.b, c.c, c.d, c.e, c.h, c.l] = regs;
        c
    }

    fn bc(&self) -> u16 {
        u16::from_be_bytes([self.b, self.c])
    }
    fn de(&self) -> u16 {
        u16::from_be_bytes([self.d, self.e])
    }
    fn hl(&self) -> u16 {
        u16::from_be_bytes([self.h, self.l])
    }
    fn set_bc(&mut self, v: u16) {
        [self.b, self.c] = v.to_be_bytes();
    }
    fn set_de(&mut self, v: u16) {
        [self.d, self.e] = v.to_be_bytes();
    }
    fn set_hl(&mut self, v: u16) {
        [self.h, self.l] = v.to_be_bytes();
    }
    fn flag(&self, m: u8) -> bool {
        self.f & m != 0
    }

    fn fetch(&mut self, bus: &mut Bus) -> u8 {
        let v = bus.rd(self.pc);
        if self.halt_bug {
            self.halt_bug = false;
        } else {
            self.pc = self.pc.wrapping_add(1);
        }
        v
    }

    fn fetch16(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.fetch(bus);
        let hi = self.fetch(bus);
        u16::from_le_bytes([lo, hi])
    }

    /// Register by its number in an opcode: B C D E H L (HL) A.
    fn r(&mut self, bus: &mut Bus, i: u8) -> u8 {
        match i & 7 {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => self.h,
            5 => self.l,
            6 => bus.rd(self.hl()),
            _ => self.a,
        }
    }

    fn w(&mut self, bus: &mut Bus, i: u8, v: u8) {
        match i & 7 {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => self.h = v,
            5 => self.l = v,
            6 => bus.wr(self.hl(), v),
            _ => self.a = v,
        }
    }

    /// Register pair by its number: BC DE HL SP.
    fn rr(&self, i: u8) -> u16 {
        match i & 3 {
            0 => self.bc(),
            1 => self.de(),
            2 => self.hl(),
            _ => self.sp,
        }
    }

    fn set_rr(&mut self, i: u8, v: u16) {
        match i & 3 {
            0 => self.set_bc(v),
            1 => self.set_de(v),
            2 => self.set_hl(v),
            _ => self.sp = v,
        }
    }

    fn push(&mut self, bus: &mut Bus, v: u16) {
        let [hi, lo] = v.to_be_bytes();
        self.sp = self.sp.wrapping_sub(1);
        bus.wr(self.sp, hi);
        self.sp = self.sp.wrapping_sub(1);
        bus.wr(self.sp, lo);
    }

    fn pop(&mut self, bus: &mut Bus) -> u16 {
        let lo = bus.rd(self.sp);
        self.sp = self.sp.wrapping_add(1);
        let hi = bus.rd(self.sp);
        self.sp = self.sp.wrapping_add(1);
        u16::from_le_bytes([lo, hi])
    }

    /// Condition by its number: NZ Z NC C.
    fn cond(&self, i: u8) -> bool {
        match i & 3 {
            0 => !self.flag(Z),
            1 => self.flag(Z),
            2 => !self.flag(C),
            _ => self.flag(C),
        }
    }

    /// The eight operations on A: ADD ADC SUB SBC AND XOR OR CP.
    fn alu(&mut self, op: u8, v: u8) {
        let a = self.a;
        let carry = u8::from(self.flag(C));
        match op & 7 {
            0 | 1 => {
                let c = if op & 7 == 1 { carry } else { 0 };
                let r = a as u16 + v as u16 + c as u16;
                self.f = if r as u8 == 0 { Z } else { 0 }
                    | if (a & 0xF) + (v & 0xF) + c > 0xF {
                        H
                    } else {
                        0
                    }
                    | if r > 0xFF { C } else { 0 };
                self.a = r as u8;
            }
            2 | 3 | 7 => {
                let c = if op & 7 == 3 { carry } else { 0 };
                let r = (a as i16) - (v as i16) - (c as i16);
                self.f = N
                    | if r as u8 == 0 { Z } else { 0 }
                    | if (a & 0xF) < (v & 0xF) + c { H } else { 0 }
                    | if r < 0 { C } else { 0 };
                if op & 7 != 7 {
                    self.a = r as u8;
                }
            }
            4 => {
                self.a = a & v;
                self.f = H | if self.a == 0 { Z } else { 0 };
            }
            5 => {
                self.a = a ^ v;
                self.f = if self.a == 0 { Z } else { 0 };
            }
            _ => {
                self.a = a | v;
                self.f = if self.a == 0 { Z } else { 0 };
            }
        }
    }

    fn inc(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.f = (self.f & C) | if r == 0 { Z } else { 0 } | if v & 0xF == 0xF { H } else { 0 };
        r
    }

    fn dec(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.f = (self.f & C) | N | if r == 0 { Z } else { 0 } | if v & 0xF == 0 { H } else { 0 };
        r
    }

    fn add_hl(&mut self, v: u16) {
        let hl = self.hl();
        let r = hl as u32 + v as u32;
        self.f = (self.f & Z)
            | if (hl & 0xFFF) + (v & 0xFFF) > 0xFFF {
                H
            } else {
                0
            }
            | if r > 0xFFFF { C } else { 0 };
        self.set_hl(r as u16);
    }

    /// SP plus a signed byte, with the flags of the low byte's addition.
    fn sp_plus(&mut self, e: u8) -> u16 {
        let sp = self.sp;
        self.f = if (sp & 0xF) + (e as u16 & 0xF) > 0xF {
            H
        } else {
            0
        } | if (sp & 0xFF) + e as u16 > 0xFF { C } else { 0 };
        sp.wrapping_add(e as i8 as u16)
    }

    fn daa(&mut self) {
        let mut a = self.a;
        let mut carry = self.flag(C);
        if self.flag(N) {
            if self.flag(H) {
                a = a.wrapping_sub(0x06);
            }
            if carry {
                a = a.wrapping_sub(0x60);
            }
        } else {
            if carry || a > 0x99 {
                a = a.wrapping_add(0x60);
                carry = true;
            }
            if self.flag(H) || self.a & 0xF > 9 {
                a = a.wrapping_add(0x06);
            }
        }
        self.f = (self.f & N) | if a == 0 { Z } else { 0 } | if carry { C } else { 0 };
        self.a = a;
    }

    /// Rotates and shifts of the CB page: RLC RRC RL RR SLA SRA SWAP SRL.
    fn shift(&mut self, kind: u8, v: u8) -> u8 {
        let carry = u8::from(self.flag(C));
        let (r, c) = match kind & 7 {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | carry, v >> 7),
            3 => (v >> 1 | carry << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | (v & 0x80), v & 1),
            6 => (v.rotate_left(4), 0),
            _ => (v >> 1, v & 1),
        };
        self.f = if r == 0 { Z } else { 0 } | if c != 0 { C } else { 0 };
        r
    }

    fn cb(&mut self, bus: &mut Bus) {
        let op = self.fetch(bus);
        let reg = op & 7;
        let n = (op >> 3) & 7;
        match op >> 6 {
            0 => {
                let v = self.r(bus, reg);
                let r = self.shift(n, v);
                self.w(bus, reg, r);
            }
            1 => {
                let v = self.r(bus, reg);
                self.f = (self.f & C) | H | if v & (1 << n) == 0 { Z } else { 0 };
            }
            2 => {
                let v = self.r(bus, reg);
                self.w(bus, reg, v & !(1 << n));
            }
            _ => {
                let v = self.r(bus, reg);
                self.w(bus, reg, v | (1 << n));
            }
        }
    }

    /// One instruction, or one interrupt entered, or one idle cycle while halted.
    ///
    /// The processor looks for interrupts while it fetches an opcode: one that arrives in
    /// that very cycle is taken, and the opcode is fetched again after the handler.
    pub fn step(&mut self, bus: &mut Bus) {
        if bus.stall != 0 {
            bus.stall -= 1;
            bus.tick();
            return;
        }
        if self.halted {
            bus.tick();
            if bus.pause != 0 {
                // A speed switch: only its end or an interrupt gets the processor going.
                bus.pause -= 1;
                if bus.pause == 0 || bus.ie & bus.iflag & 0x1F != 0 {
                    bus.pause = 0;
                    self.halted = false;
                    bus.halted = false;
                }
                return;
            }
            if bus.wakes() {
                self.halted = false;
                bus.halted = false;
                // HALT's second cycle already reads the next byte. With an interrupt
                // waiting by then and interrupts off, the byte is run without moving
                // on from it, as when the interrupt was there from the start.
                self.halt_bug = self.halt_first && !self.ime && bus.ie & bus.iflag & 0x1F != 0;
            } else {
                bus.doze();
            }
            self.halt_first = false;
            return;
        }
        let op = bus.rd(self.pc);
        if self.ime && bus.ie & bus.iflag & 0x1F != 0 {
            self.ime = false;
            self.ei = 0;
            self.halt_bug = false;
            bus.tick();
            bus.tick();
            let [hi, lo] = self.pc.to_be_bytes();
            self.sp = self.sp.wrapping_sub(1);
            bus.wr(self.sp, hi);
            // The interrupt is chosen after the first half of the push, which may have
            // landed on IE; the second half comes too late to change it.
            let now = bus.ie & bus.iflag & 0x1F;
            self.sp = self.sp.wrapping_sub(1);
            bus.wr(self.sp, lo);
            if now == 0 {
                self.pc = 0;
            } else {
                let n = now.trailing_zeros() as u16;
                bus.iflag &= !(1 << n);
                self.pc = 0x40 + n * 8;
            }
            return;
        }
        if self.ei != 0 {
            // EI of the instruction before: on from the next fetch.
            self.ei = 0;
            self.ime = true;
        }
        if self.halt_bug {
            self.halt_bug = false;
        } else {
            self.pc = self.pc.wrapping_add(1);
        }
        self.exec(bus, op);
    }

    fn exec(&mut self, bus: &mut Bus, op: u8) {
        match op {
            0x00 => {}
            0x01 | 0x11 | 0x21 | 0x31 => {
                let v = self.fetch16(bus);
                self.set_rr(op >> 4, v);
            }
            0x02 => bus.wr(self.bc(), self.a),
            0x12 => bus.wr(self.de(), self.a),
            0x22 => {
                let hl = self.hl();
                bus.wr(hl, self.a);
                self.set_hl(hl.wrapping_add(1));
            }
            0x32 => {
                let hl = self.hl();
                bus.wr(hl, self.a);
                self.set_hl(hl.wrapping_sub(1));
            }
            0x0A => self.a = bus.rd(self.bc()),
            0x1A => self.a = bus.rd(self.de()),
            0x2A => {
                let hl = self.hl();
                self.a = bus.rd(hl);
                self.set_hl(hl.wrapping_add(1));
            }
            0x3A => {
                let hl = self.hl();
                self.a = bus.rd(hl);
                self.set_hl(hl.wrapping_sub(1));
            }
            0x03 | 0x13 | 0x23 | 0x33 => {
                let v = self.rr(op >> 4);
                bus.idle(v);
                self.set_rr(op >> 4, v.wrapping_add(1));
            }
            0x0B | 0x1B | 0x2B | 0x3B => {
                let v = self.rr(op >> 4);
                bus.idle(v);
                self.set_rr(op >> 4, v.wrapping_sub(1));
            }
            0x04 | 0x0C | 0x14 | 0x1C | 0x24 | 0x2C | 0x34 | 0x3C => {
                let v = self.r(bus, op >> 3);
                let r = self.inc(v);
                self.w(bus, op >> 3, r);
            }
            0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D => {
                let v = self.r(bus, op >> 3);
                let r = self.dec(v);
                self.w(bus, op >> 3, r);
            }
            0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E => {
                let v = self.fetch(bus);
                self.w(bus, op >> 3, v);
            }
            0x07 => {
                self.a = self.a.rotate_left(1);
                self.f = if self.a & 1 != 0 { C } else { 0 };
            }
            0x0F => {
                self.f = if self.a & 1 != 0 { C } else { 0 };
                self.a = self.a.rotate_right(1);
            }
            0x17 => {
                let c = u8::from(self.flag(C));
                self.f = if self.a & 0x80 != 0 { C } else { 0 };
                self.a = self.a << 1 | c;
            }
            0x1F => {
                let c = u8::from(self.flag(C));
                self.f = if self.a & 1 != 0 { C } else { 0 };
                self.a = self.a >> 1 | c << 7;
            }
            0x08 => {
                let at = self.fetch16(bus);
                let [lo, hi] = self.sp.to_le_bytes();
                bus.wr(at, lo);
                bus.wr(at.wrapping_add(1), hi);
            }
            0x09 | 0x19 | 0x29 | 0x39 => {
                self.add_hl(self.rr(op >> 4));
                bus.tick();
            }
            0x10 => {
                // STOP: on the colour model it carries out an armed speed switch.
                // The byte after it is skipped, unless a switch finds an interrupt
                // waiting.
                if !(bus.switch_armed() && bus.ie & bus.iflag & 0x1F != 0) {
                    self.fetch(bus);
                }
                if bus.stop() {
                    self.halted = true;
                    self.halt_first = false;
                    bus.halted = true;
                }
            }
            0x18 => {
                let e = self.fetch(bus) as i8;
                self.pc = self.pc.wrapping_add(e as u16);
                bus.tick();
            }
            0x20 | 0x28 | 0x30 | 0x38 => {
                let e = self.fetch(bus) as i8;
                if self.cond(op >> 3) {
                    self.pc = self.pc.wrapping_add(e as u16);
                    bus.tick();
                }
            }
            0x27 => self.daa(),
            0x2F => {
                self.a = !self.a;
                self.f |= N | H;
            }
            0x37 => self.f = (self.f & Z) | C,
            0x3F => self.f = (self.f & Z) | if self.flag(C) { 0 } else { C },
            0x76 => {
                if bus.ie & bus.iflag & 0x1F == 0 {
                    self.halted = true;
                    self.halt_first = true;
                    bus.halted = true;
                } else if !self.ime {
                    self.halt_bug = true;
                } else {
                    // Only after EI: the interrupt is taken, and comes back to this
                    // HALT.
                    self.pc = self.pc.wrapping_sub(1);
                }
            }
            0x40..=0x7F => {
                // LD B,B does nothing; test programs use it to say they are done.
                self.marker |= op == 0x40;
                let v = self.r(bus, op);
                self.w(bus, op >> 3, v);
            }
            0x80..=0xBF => {
                let v = self.r(bus, op);
                self.alu(op >> 3, v);
            }
            0xC0 | 0xC8 | 0xD0 | 0xD8 => {
                bus.tick();
                if self.cond(op >> 3) {
                    self.pc = self.pop(bus);
                    bus.tick();
                }
            }
            0xC9 | 0xD9 => {
                self.pc = self.pop(bus);
                bus.tick();
                if op == 0xD9 {
                    self.ime = true;
                }
            }
            0xC1 | 0xD1 | 0xE1 => {
                let v = self.pop(bus);
                self.set_rr(op >> 4, v);
            }
            0xF1 => {
                let v = self.pop(bus);
                [self.a, self.f] = v.to_be_bytes();
                self.f &= 0xF0;
            }
            0xC5 | 0xD5 | 0xE5 => {
                bus.idle(self.sp);
                self.push(bus, self.rr(op >> 4));
            }
            0xF5 => {
                bus.idle(self.sp);
                self.push(bus, u16::from_be_bytes([self.a, self.f]));
            }
            0xC2 | 0xCA | 0xD2 | 0xDA => {
                let at = self.fetch16(bus);
                if self.cond(op >> 3) {
                    self.pc = at;
                    bus.tick();
                }
            }
            0xC3 => {
                self.pc = self.fetch16(bus);
                bus.tick();
            }
            0xE9 => self.pc = self.hl(),
            0xC4 | 0xCC | 0xD4 | 0xDC => {
                let at = self.fetch16(bus);
                if self.cond(op >> 3) {
                    bus.idle(self.sp);
                    self.push(bus, self.pc);
                    self.pc = at;
                }
            }
            0xCD => {
                let at = self.fetch16(bus);
                bus.idle(self.sp);
                self.push(bus, self.pc);
                self.pc = at;
            }
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let v = self.fetch(bus);
                self.alu(op >> 3, v);
            }
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
                bus.idle(self.sp);
                self.push(bus, self.pc);
                self.pc = (op & 0x38) as u16;
            }
            0xCB => self.cb(bus),
            0xE0 => {
                let n = self.fetch(bus);
                bus.wr(0xFF00 | n as u16, self.a);
            }
            0xF0 => {
                let n = self.fetch(bus);
                self.a = bus.rd(0xFF00 | n as u16);
            }
            0xE2 => bus.wr(0xFF00 | self.c as u16, self.a),
            0xF2 => self.a = bus.rd(0xFF00 | self.c as u16),
            0xE8 => {
                let e = self.fetch(bus);
                self.sp = self.sp_plus(e);
                bus.tick();
                bus.tick();
            }
            0xF8 => {
                let e = self.fetch(bus);
                let v = self.sp_plus(e);
                self.set_hl(v);
                bus.tick();
            }
            0xF9 => {
                self.sp = self.hl();
                bus.idle(self.sp);
            }
            0xEA => {
                let at = self.fetch16(bus);
                bus.wr(at, self.a);
            }
            0xFA => {
                let at = self.fetch16(bus);
                self.a = bus.rd(at);
            }
            0xF3 => {
                self.ime = false;
                self.ei = 0;
            }
            0xFB => self.ei = 1,
            // Opcodes the processor does not have (it locks up on them): passed over. Older
            // test programs end on one of them.
            0xED => self.marker = true,
            _ => {}
        }
    }

    pub fn save(&self, w: &mut Writer) {
        for v in [
            self.a, self.f, self.b, self.c, self.d, self.e, self.h, self.l,
        ] {
            w.u8(v);
        }
        w.u16(self.sp);
        w.u16(self.pc);
        w.u8(u8::from(self.ime)
            | u8::from(self.halted) << 1
            | u8::from(self.halt_bug) << 2
            | u8::from(self.halt_first) << 3);
        w.u8(self.ei);
    }

    pub fn load(&mut self, r: &mut Reader) -> Result<(), StateError> {
        self.a = r.u8()?;
        self.f = r.u8()? & 0xF0;
        self.b = r.u8()?;
        self.c = r.u8()?;
        self.d = r.u8()?;
        self.e = r.u8()?;
        self.h = r.u8()?;
        self.l = r.u8()?;
        self.sp = r.u16()?;
        self.pc = r.u16()?;
        let bits = r.u8()?;
        self.ime = bits & 1 != 0;
        self.halted = bits & 2 != 0;
        self.halt_bug = bits & 4 != 0;
        self.halt_first = bits & 8 != 0;
        self.ei = r.u8()?.min(1);
        Ok(())
    }
}
