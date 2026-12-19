//! The recompiler: the game's code, a block at a time, turned into the reader's own ARM code
//! and run from there, rather than an instruction at a time through the interpreter.
//!
//! The reader's processor (an ARMv7 Cortex-A7) runs the GBA's ARM instructions itself: an
//! addition, a compare, a shift, a multiply mean the same on both, flags and conditions too.
//! So a block is mostly the game's own instructions with the registers swapped: the game's
//! registers stay in [`Cpu::r`], each instruction loads what it reads into the reader's
//! registers, runs on them, and stores what it wrote back. The game's flags live in the
//! reader's own flags for the length of the block. Thumb instructions are first turned into
//! the ARM instruction that does the same. Memory goes through the bus, as the interpreter's
//! does, so the I/O registers, the wait states and the saves behave the same; anything rare
//! (mode changes, block transfers, the BIOS's calls) is done by the interpreter, called for
//! that one instruction. A block ends at a jump, or after [`MOST`] instructions, and hands
//! back how many clocks it took.
//!
//! Code is made from the cartridge and from the two work memories. A write to a page of work
//! memory that code was made from throws that code away; code anywhere else (in video
//! memory, as the NES classics run) stays with the interpreter.
//!
//! Only on an ARM processor: elsewhere [`Jit::new`] gives `None` and the interpreter runs.

use std::collections::HashMap;

use crate::bus::{code_page, Bus};
use crate::cpu::Cpu;

/// The most guest instructions in a block.
const MOST: usize = 40;

// The reader's registers in a block: r0 to r3 and r12 are for working (and for calls); r4 and
// r5 keep values across a call; r6 counts the clocks of the blocks run before this one (they
// run on into each other, see [`Block::leave`]); r8 counts the clocks only known as the block runs (a
// multiply's, a quick memory access's); r9 points at the bus, r10 at the processor's
// registers.
const CHAIN: u32 = 6;
const EXTRA: u32 = 8;
const BUS: u32 = 9;
const CTX: u32 = 10;

const AL: u32 = 0xE;

// The offsets below are written into load and store instructions, which hold twelve bits.
const _: () = {
    assert!(std::mem::offset_of!(Cpu, cpsr) < 4096);
    assert!(std::mem::offset_of!(Cpu, next) < 4096);
    assert!(std::mem::offset_of!(Cpu, flushed) < 4096);
    assert!(std::mem::offset_of!(Bus, cycles) < 4096);
    assert!(std::mem::offset_of!(Bus, next_event) < 4096);
    assert!(std::mem::offset_of!(Bus, pending) < 4096);
    assert!(std::mem::offset_of!(Bus, stop) < 4096);
};

fn off_cpsr() -> u32 {
    std::mem::offset_of!(Cpu, cpsr) as u32
}
fn off_next() -> u32 {
    std::mem::offset_of!(Cpu, next) as u32
}
fn off_flushed() -> u32 {
    std::mem::offset_of!(Cpu, flushed) as u32
}
fn off_cycles() -> u32 {
    std::mem::offset_of!(Bus, cycles) as u32
}
fn off_next_event() -> u32 {
    std::mem::offset_of!(Bus, next_event) as u32
}
fn off_pending() -> u32 {
    std::mem::offset_of!(Bus, pending) as u32
}
fn off_stop() -> u32 {
    std::mem::offset_of!(Bus, stop) as u32
}

/// Where a block's code is entered from another block: after the prologue's first four
/// words, which only the dispatcher's call needs.
const ENTRY: usize = 16;

/// An ARM branch at `from` to `to` (byte places in the code memory).
fn branch(from: usize, to: usize) -> u32 {
    0xEA00_0000 | ((to as i32 - from as i32 - 8) >> 2) as u32 & 0x00FF_FFFF
}

/// The reader's ARM code for one block, as words.
#[derive(Default)]
pub struct Asm {
    pub w: Vec<u32>,
}

impl Asm {
    fn put(&mut self, op: u32) {
        self.w.push(op);
    }

    fn here(&self) -> usize {
        self.w.len()
    }

    /// A branch at `at` (made with [`branch_hole`](Self::branch_hole)) now goes here.
    fn land(&mut self, at: usize) {
        let off = (self.here() as i32 - at as i32 - 2) as u32 & 0x00FF_FFFF;
        self.w[at] |= off;
    }

    /// A branch on `cond` to a place not yet known: [`land`](Self::land) it.
    fn branch_hole(&mut self, cond: u32) -> usize {
        let at = self.here();
        self.put(cond << 28 | 0x0A00_0000);
        at
    }

    fn mov_imm(&mut self, rd: u32, v: u32) {
        // MOVW, then MOVT if the top half is not zero.
        self.put(0xE300_0000 | (v >> 12 & 0xF) << 16 | rd << 12 | (v & 0xFFF));
        if v >> 16 != 0 {
            let t = v >> 16;
            self.put(0xE340_0000 | (t >> 12 & 0xF) << 16 | rd << 12 | (t & 0xFFF));
        }
    }

    fn mov(&mut self, rd: u32, rm: u32) {
        self.put(0xE1A0_0000 | rd << 12 | rm);
    }

    /// A guest register into `host` (r15 reads as `pc`).
    fn load_reg(&mut self, host: u32, guest: u32, pc: u32) {
        if guest == 15 {
            self.mov_imm(host, pc);
        } else {
            self.put(0xE590_0000 | CTX << 16 | host << 12 | (guest * 4));
        }
    }

    fn store_reg(&mut self, cond: u32, host: u32, guest: u32) {
        self.put(cond << 28 | 0x0580_0000 | CTX << 16 | host << 12 | (guest * 4));
    }

    /// Call `f`, its arguments already in r0 to r3.
    fn call(&mut self, f: usize) {
        self.mov_imm(12, f as u32);
        self.put(0xE12F_FF3C); // blx r12
    }

    /// The reader's flags into the game's status register.
    fn store_flags(&mut self) {
        self.put(0xE10F_0000); // mrs r0, cpsr
        self.put(0xE590_1000 | CTX << 16 | off_cpsr()); // ldr r1, [ctx, #cpsr]
        self.put(0xE3C1_120F); // bic r1, r1, #0xF0000000
        self.put(0xE200_020F); // and r0, r0, #0xF0000000
        self.put(0xE181_1000); // orr r1, r1, r0
        self.put(0xE580_1000 | CTX << 16 | off_cpsr()); // str r1, [ctx, #cpsr]
    }

    /// The game's flags into the reader's.
    fn load_flags(&mut self) {
        self.put(0xE590_0000 | CTX << 16 | off_cpsr()); // ldr r0, [ctx, #cpsr]
        self.put(0xE128_F000); // msr cpsr_f, r0
    }

    fn prologue(&mut self) {
        // Ten registers, so the stack stays on 8 bytes for the calls.
        self.put(0xE92D_5FF0); // push {r4-r12, lr}
        self.mov(CTX, 0);
        self.mov(BUS, 1);
        self.put(0xE3A0_0000 | CHAIN << 12); // mov r6, #0
        // ENTRY: another block goes on into this one here.
        self.put(0xE3A0_0000 | EXTRA << 12); // mov r8, #0
        self.load_flags();
    }

    /// Back to the dispatcher with `cycles` (and the clocks counted as it ran); the status
    /// register and where to go on are already stored. [`REFILL`] in `cycles` asks the
    /// dispatcher to count the refill of the pipeline at a place only known now.
    fn ret(&mut self, cycles: u32) {
        self.mov_imm(0, cycles);
        self.put(0xE080_0000 | EXTRA); // add r0, r0, r8
        self.put(0xE080_0000 | CHAIN); // add r0, r0, r6
        self.put(0xE8BD_9FF0); // pop {r4-r12, pc}
    }

    /// Leave for `next`, a place known now.
    fn exit_to(&mut self, next: u32, cycles: u32) {
        self.store_flags();
        self.mov_imm(0, next);
        self.exit_with_r0(cycles);
    }

    /// Leave for the place in r0 (aligned already).
    fn exit_with_r0(&mut self, cycles: u32) {
        self.put(0xE580_0000 | CTX << 16 | off_next());
        self.put(0xE3A0_0001); // mov r0, #1
        self.put(0xE5C0_0000 | CTX << 16 | off_flushed()); // strb r0, [ctx, #flushed]
        self.ret(cycles);
    }

    /// Leave for the place in `reg`, made a halfword or word as the state is.
    fn exit_dynamic(&mut self, reg: u32, thumb: bool, cycles: u32) {
        if reg != 4 {
            self.mov(4, reg);
        }
        self.store_flags();
        let mask = if thumb { 1 } else { 3 };
        self.put(0xE3C4_0000 | mask); // bic r0, r4, #mask
        self.exit_with_r0(cycles | REFILL);
    }

    /// BX: leave for the place in r4, in the state its bottom bit says.
    fn exit_bx(&mut self, cycles: u32) {
        self.store_flags();
        self.put(0xE590_1000 | CTX << 16 | off_cpsr()); // ldr r1, [ctx, #cpsr]
        self.put(0xE314_0001); // tst r4, #1
        self.put(0x1381_1020); // orrne r1, r1, #0x20
        self.put(0x03C1_1020); // biceq r1, r1, #0x20
        self.put(0x13C4_0001); // bicne r0, r4, #1
        self.put(0x03C4_0003); // biceq r0, r4, #3
        self.put(0xE580_1000 | CTX << 16 | off_cpsr()); // str r1, [ctx, #cpsr]
        self.exit_with_r0(cycles | REFILL);
    }

    /// The clocks a multiply by `r2` takes, as the console counts them, added to r8.
    fn mul_clocks(&mut self, signed: bool) {
        if signed {
            self.put(0xE022_CFC2); // eor r12, r2, r2, asr #31
        } else {
            self.put(0xE1A0_C002); // mov r12, r2
        }
        self.put(0xE16F_CF1C); // clz r12, r12
        self.put(0xE1A0_C1AC); // lsr r12, r12, #3: 0 to 4
        self.put(0xE04C_C12C); // sub r12, r12, r12, lsr #2: 0 to 3
        self.put(0xE288_8004); // add r8, r8, #4
        self.put(0xE040_000C | EXTRA << 16 | EXTRA << 12); // sub r8, r8, r12
    }
}

/// Set in the clocks a block gives back: the pipeline is refilled at the new place, whose
/// clocks the dispatcher counts.
const REFILL: u32 = 1 << 31;

/// Set in the clocks a block gives back: it was a wait, going round again.
const WAITED: u32 = 1 << 30;

/// How a Thumb instruction is made.
enum Thumb {
    /// As this ARM instruction (r15 reads as `pc`).
    Arm(u32, u32),
    /// A register set to a value known now, taking so many clocks more.
    Const(u32, u32, u32),
    Branch(u32, u32),
    /// The two halves of a BL together: to `target`, returning to `ret`.
    Call(u32, u32),
    Bx(u32),
    Interp,
}

/// Where each slow access of the blocks returns to (in the reader's code): the r15 of the
/// guest instruction there, the clocks its block had counted up to it, and its state.
type Sites = HashMap<u32, (u32, u32, bool), Fx>;

thread_local! {
    static SITES: std::cell::Cell<*const Sites> = const { std::cell::Cell::new(std::ptr::null()) };
}

/// A slow access, made at its time: the clocks counted so far in the blocks (that the bus
/// has not yet) are added around it, and what open bus shows is the code at its place.
fn at_site<R>(bus: &mut Bus, ret: u32, f: impl FnOnce(&mut Bus) -> R) -> R {
    let site = SITES.with(|s| {
        let p = s.get();
        if p.is_null() { None } else { unsafe { (*p).get(&ret).copied() } }
    });
    let pending = match site {
        Some((r15, cycles, thumb)) => {
            bus.prefetch = r15;
            bus.prefetch_thumb = thumb;
            // (The clocks counted as the block ran can be below nothing for a moment: a
            // fetch from the prefetch buffer gives some back.)
            cycles.wrapping_add(bus.pending) as u64
        }
        None => 0,
    };
    bus.cycles += pending;
    let v = f(bus);
    bus.cycles -= pending;
    v
}

extern "C" fn ld32(bus: *mut Bus, addr: u32, _: u32, ret: u32) -> u32 {
    at_site(unsafe { &mut *bus }, ret, |bus| bus.read32(addr).rotate_right((addr & 3) * 8))
}

extern "C" fn ld16(bus: *mut Bus, addr: u32, _: u32, ret: u32) -> u32 {
    at_site(unsafe { &mut *bus }, ret, |bus| (bus.read16(addr) as u32).rotate_right((addr & 1) * 8))
}

extern "C" fn ld8(bus: *mut Bus, addr: u32, _: u32, ret: u32) -> u32 {
    at_site(unsafe { &mut *bus }, ret, |bus| bus.read8(addr) as u32)
}

extern "C" fn lds8(bus: *mut Bus, addr: u32, _: u32, ret: u32) -> u32 {
    at_site(unsafe { &mut *bus }, ret, |bus| bus.read8(addr) as i8 as u32)
}

extern "C" fn lds16(bus: *mut Bus, addr: u32, _: u32, ret: u32) -> u32 {
    at_site(unsafe { &mut *bus }, ret, |bus| {
        if addr & 1 != 0 {
            bus.read8(addr) as i8 as u32
        } else {
            bus.read16(addr) as i16 as u32
        }
    })
}

extern "C" fn st32(bus: *mut Bus, addr: u32, v: u32, ret: u32) {
    at_site(unsafe { &mut *bus }, ret, |bus| bus.write32(addr, v));
}

extern "C" fn st16(bus: *mut Bus, addr: u32, v: u32, ret: u32) {
    at_site(unsafe { &mut *bus }, ret, |bus| bus.write16(addr, v as u16));
}

extern "C" fn st8(bus: *mut Bus, addr: u32, v: u32, ret: u32) {
    at_site(unsafe { &mut *bus }, ret, |bus| bus.write8(addr, v as u8));
}

/// One instruction by the interpreter: `at` its address, with bit 0 set in Thumb state.
/// Gives 1 if it went somewhere else (the pipeline is refilled) and 2 if it called the BIOS
/// (which counts its own way back), when the block must end; else 0.
extern "C" fn interp(cpu: *mut Cpu, bus: *mut Bus, op: u32, at: u32) -> u32 {
    let (cpu, bus) = unsafe { (&mut *cpu, &mut *bus) };
    let thumb = at & 1 != 0;
    let pc = at & !1;
    let size = if thumb { 2 } else { 4 };
    cpu.next = pc.wrapping_add(size);
    cpu.r[15] = pc.wrapping_add(size * 2);
    cpu.flushed = false;
    let control = cpu.cpsr & 0xFF;
    bus.nonseq = false;
    // At its time, as a slow access is (see `at_site`), its own code on the bus.
    let pending = bus.pending as u64;
    bus.cycles += pending;
    bus.prefetch = cpu.r[15];
    bus.prefetch_thumb = thumb;
    if thumb {
        cpu.thumb_op(bus, op as u16);
    } else if cpu.cond(op >> 28) {
        cpu.arm_op(bus, op);
    }
    // The bus carried data: the next fetch is not sequential (a jump's refill counts it).
    if bus.nonseq && !cpu.flushed {
        bus.cycles = bus.cycles.wrapping_add_signed(bus.nonseq_cost(cpu.next, thumb) as i64);
    }
    bus.nonseq = false;
    bus.cycles -= pending;
    // A new mode, or interrupts let in: back to the dispatcher before going on to another
    // block.
    if cpu.cpsr & 0xFF != control {
        bus.stop = true;
    }
    if cpu.flushed {
        1
    } else {
        2 * cpu.swi.is_some() as u32
    }
}

/// Turning one block of guest code into the reader's.
struct Block<'a> {
    a: Asm,
    bus: &'a Bus,
    thumb: bool,
    /// Clocks so far.
    cycles: u32,
    /// The block has ended (a jump that is always taken).
    done: bool,
    /// The stubs' table (see [`Stubs`]).
    table: u32,
    /// Where it starts, and whether it is a wait (see [`Wait`]).
    start: u32,
    wait: bool,
    /// Branches to put in once their target's block is made: where, and the target (with
    /// bit 0 set in Thumb state).
    links: Vec<(usize, u32)>,
    /// The slow accesses' return places (words into the block), and their r15 and clocks.
    sites: Vec<(usize, u32, u32)>,
}

impl Block<'_> {
    /// The clocks to refill the pipeline at `target`, known now.
    fn refill(&self, target: u32) -> u32 {
        self.bus.refill_cost(target, self.thumb)
    }

    /// The bus carried data (when the instruction runs): the next fetch, at `next`, is
    /// not sequential.
    fn after_data(&mut self, next: u32) {
        let n = self.bus.nonseq_cost(next, self.thumb);
        if n > 0 {
            self.a.put(0xE280_0000 | EXTRA << 16 | EXTRA << 12 | n as u32); // add r8, r8, #n
        } else if n < 0 {
            // From the prefetch buffer: clocks back.
            self.a.put(0xE240_0000 | EXTRA << 16 | EXTRA << 12 | n.unsigned_abs()); // sub r8, r8, #n
        }
    }

    /// Leave for `target`, a place known now, having taken `cycles`. If the target is code
    /// that is made into blocks, the block goes on into its block (when made: the branch is
    /// put in then, see [`Jit::make`]) while the bus has no event due and nothing asked to
    /// stop; otherwise back to the dispatcher. A wait going round again always goes back.
    fn leave(&mut self, target: u32, cycles: u32) {
        if target == self.start && self.wait {
            self.a.exit_to(target, cycles | WAITED);
            return;
        }
        if !compiles(target) {
            self.a.exit_to(target, cycles);
            return;
        }
        let a = &mut self.a;
        a.store_flags();
        a.mov_imm(0, cycles);
        a.put(0xE080_0000 | CHAIN << 16 | CHAIN << 12); // add r6, r6, r0
        a.put(0xE080_0000 | CHAIN << 16 | CHAIN << 12 | EXTRA); // add r6, r6, r8
        a.put(0xE3A0_0000 | EXTRA << 12); // mov r8, #0
        a.put(0xE590_0000 | BUS << 16 | off_cycles()); // ldr r0, [bus, #cycles]
        a.put(0xE590_1000 | BUS << 16 | off_next_event()); // ldr r1, [bus, #next_event]
        a.put(0xE5D0_2000 | BUS << 16 | off_stop()); // ldrb r2, [bus, #stop]
        a.put(0xE080_0000 | CHAIN); // add r0, r0, r6
        a.put(0xE040_0001); // sub r0, r0, r1
        a.put(0xE352_0000); // cmp r2, #0
        let stop = a.branch_hole(0x1); // bne
        a.put(0xE350_0000); // cmp r0, #0
        let due = a.branch_hole(0xA); // bge
        // Goes to the target's block once it is made.
        let site = a.branch_hole(AL);
        self.links.push((site, target | self.thumb as u32));
        let a = &mut self.a;
        a.land(stop);
        a.land(due);
        a.land(site);
        // The flags are stored already (and the compares above changed the reader's).
        a.mov_imm(0, target);
        a.exit_with_r0(0);
    }

    /// Done by the interpreter, ending the block if it jumps.
    fn interp(&mut self, op: u32, at: u32) {
        self.a.store_flags();
        // The clocks counted so far, for the interpreter to run it at its time.
        self.a.mov_imm(12, self.cycles);
        self.a.put(0xE08C_C000 | CHAIN); // add r12, r12, r6
        self.a.put(0xE08C_C000 | EXTRA); // add r12, r12, r8
        self.a.put(0xE580_C000 | BUS << 16 | off_pending()); // str r12, [bus, #pending]
        self.a.mov(0, CTX);
        self.a.mov(1, BUS);
        self.a.mov_imm(2, op);
        self.a.mov_imm(3, at | self.thumb as u32);
        self.a.call(interp as *const () as usize);
        self.a.put(0xE350_0000); // cmp r0, #0
        let stay = self.a.branch_hole(0x0); // beq
        self.a.put(0xE350_0001); // cmp r0, #1
        let jumped = self.a.branch_hole(0x0); // beq
        self.a.ret(self.cycles);
        self.a.land(jumped);
        self.a.ret(self.cycles | REFILL);
        self.a.land(stay);
        self.a.load_flags();
    }

    /// An ARM instruction at `at`, r15 reading as `pc`; `fallback` is the instruction the
    /// interpreter is given if this cannot be made here.
    fn arm(&mut self, op: u32, at: u32, pc: u32, fallback: (u32, u32)) {
        let cond = op >> 28;
        if cond == 0xF {
            return;
        }
        let interp = |b: &mut Block| b.interp(fallback.0, fallback.1);
        match (op >> 25) & 7 {
            0 | 1 => {
                let imm = op & (1 << 25) != 0;
                if !imm && op & 0x0FFF_FFF0 == 0x012F_FF10 {
                    // BX
                    self.cond_exit(cond, |b| {
                        b.a.load_reg(4, op & 15, pc);
                        b.a.exit_bx(b.cycles);
                    });
                } else if !imm && op & 0x0FC0_00F0 == 0x0000_0090 {
                    self.mul(op, pc, fallback);
                } else if !imm && op & 0x0F80_00F0 == 0x0080_0090 {
                    self.mul_long(op, pc, fallback);
                } else if !imm && op & 0x0FB0_0FF0 == 0x0100_0090 {
                    interp(self);
                } else if !imm && op & 0x90 == 0x90 {
                    self.halfword(op, pc, fallback);
                } else if op & 0x0190_0000 == 0x0100_0000 {
                    interp(self);
                } else {
                    self.data(op, pc, fallback);
                }
            }
            2 | 3 => {
                if op & 0x0200_0010 == 0x0200_0010 {
                    interp(self);
                } else {
                    self.single(op, pc, fallback);
                }
            }
            5 => {
                let off = ((op << 8) as i32 >> 6) as u32;
                let target = pc.wrapping_add(off);
                let link = op & (1 << 24) != 0;
                self.cond_exit(cond, |b| {
                    if link {
                        b.a.mov_imm(0, at.wrapping_add(4));
                        b.a.store_reg(AL, 0, 14);
                    }
                    let cycles = b.cycles + b.refill(target);
                    b.leave(target, cycles);
                });
            }
            4 => self.multiple(op, pc, fallback),
            _ => interp(self),
        }
    }

    /// An exit taken when `cond` holds; one always taken ends the block.
    fn cond_exit(&mut self, cond: u32, exit: impl FnOnce(&mut Block)) {
        if cond == AL {
            exit(self);
            self.done = true;
        } else {
            let skip = self.a.branch_hole(cond ^ 1);
            exit(self);
            self.a.land(skip);
        }
    }

    fn data(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let cond = op >> 28;
        let code = (op >> 21) & 15;
        let s = op & (1 << 20) != 0;
        let rn = (op >> 16) & 15;
        let rd = (op >> 12) & 15;
        let imm = op & (1 << 25) != 0;
        let by_reg = !imm && op & 0x10 != 0;
        if rd == 15 && s {
            return self.interp(fallback.0, fallback.1);
        }
        // r15 reads one instruction further on when shifting by a register.
        let read_pc = if by_reg { pc.wrapping_add(4) } else { pc };
        if !matches!(code, 0xD | 0xF) {
            self.a.load_reg(0, rn, read_pc);
        }
        let mut host = op & 0xFFF0_0000;
        if !imm {
            self.a.load_reg(1, op & 15, read_pc);
            if by_reg {
                self.a.load_reg(2, (op >> 8) & 15, read_pc);
                host |= (op & 0xF0) | 2 << 8 | 1;
                self.cycles += 1;
            } else {
                host |= (op & 0xFF0) | 1;
            }
        } else {
            host |= op & 0xFFF;
        }
        let compare = (8..=11).contains(&code);
        if !compare {
            host |= 3 << 12;
        }
        if s && !compare && cond != AL {
            // It sets the flags its own condition is of: the result is stored by the flags
            // as they were before it (ADCEQS leaving a number that is not zero still wrote
            // it), so the two are jumped over together rather than each asked the condition.
            let skip = self.a.branch_hole(cond ^ 1);
            self.a.put(host & 0x0FFF_FFFF | AL << 28);
            self.a.store_reg(AL, 3, rd);
            self.a.land(skip);
            return;
        }
        self.a.put(host);
        if compare {
            return;
        }
        if rd == 15 {
            let thumb = self.thumb;
            self.cond_exit(cond, |b| b.a.exit_dynamic(3, thumb, b.cycles));
        } else {
            self.a.store_reg(cond, 3, rd);
        }
    }

    fn mul(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let rd = (op >> 16) & 15;
        let (rn, rs, rm) = ((op >> 12) & 15, (op >> 8) & 15, op & 15);
        if rd == 15 {
            return self.interp(fallback.0, fallback.1);
        }
        let cond = op >> 28;
        let skip = (cond != AL).then(|| self.a.branch_hole(cond ^ 1));
        self.a.load_reg(0, rn, pc);
        self.a.load_reg(2, rs, pc);
        self.a.load_reg(1, rm, pc);
        self.a.mul_clocks(true);
        self.a.put((op & 0x0FF0_00F0) | AL << 28 | 3 << 16 | 2 << 8 | 1);
        self.a.store_reg(AL, 3, rd);
        // The accumulate's clock, then the next fetch not sequential.
        if op & (1 << 21) != 0 {
            self.a.put(0xE280_0001 | EXTRA << 16 | EXTRA << 12); // add r8, r8, #1
        }
        self.after_data(self.next_of(pc));
        if let Some(s) = skip {
            self.a.land(s);
        }
    }

    fn mul_long(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let (hi, lo) = ((op >> 16) & 15, (op >> 12) & 15);
        let (rs, rm) = ((op >> 8) & 15, op & 15);
        if hi == 15 || lo == 15 || hi == lo || rs == 15 || rm == 15 {
            return self.interp(fallback.0, fallback.1);
        }
        let cond = op >> 28;
        let skip = (cond != AL).then(|| self.a.branch_hole(cond ^ 1));
        self.a.load_reg(3, hi, 0);
        self.a.load_reg(4, lo, 0);
        self.a.load_reg(2, rs, 0);
        self.a.load_reg(1, rm, 0);
        self.a.mul_clocks(op & (1 << 22) != 0);
        self.a.put((op & 0x0FF0_00F0) | AL << 28 | 3 << 16 | 4 << 12 | 2 << 8 | 1);
        self.a.store_reg(AL, 4, lo);
        self.a.store_reg(AL, 3, hi);
        let extra = 1 + ((op >> 21) & 1);
        self.a.put(0xE280_0000 | EXTRA << 16 | EXTRA << 12 | extra); // add r8, r8, #extra
        self.after_data(self.next_of(pc));
        if let Some(s) = skip {
            self.a.land(s);
        }
    }

    /// A load or store of a word or byte.
    fn single(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let (pre, up, byte, wb, load) =
            (op & (1 << 24) != 0, op & (1 << 23) != 0, op & (1 << 22) != 0, op & (1 << 21) != 0, op & (1 << 20) != 0);
        let (rn, rd) = ((op >> 16) & 15, (op >> 12) & 15);
        if (!pre && wb) || ((!pre || wb) && rn == 15) {
            return self.interp(fallback.0, fallback.1);
        }
        let offset = if op & (1 << 25) != 0 {
            Offset::Shifted(op & 15, op & 0xFE0)
        } else {
            Offset::Imm(op & 0xFFF)
        };
        let f = match (load, byte) {
            (true, false) => LD32,
            (true, true) => LD8,
            (false, false) => ST32,
            (false, true) => ST8,
        };
        self.access(op >> 28, Access { pre, up, wb: wb || !pre, load, rn, rd, offset, f }, pc);
    }

    fn halfword(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let (pre, up, wb, load) = (op & (1 << 24) != 0, op & (1 << 23) != 0, op & (1 << 21) != 0, op & (1 << 20) != 0);
        let (rn, rd) = ((op >> 16) & 15, (op >> 12) & 15);
        let kind = (op >> 5) & 3;
        if (!load && kind != 1) || ((!pre || wb) && rn == 15) {
            return self.interp(fallback.0, fallback.1);
        }
        let offset = if op & (1 << 22) != 0 {
            Offset::Imm((op >> 4) & 0xF0 | op & 15)
        } else {
            Offset::Shifted(op & 15, 0)
        };
        let f = match (load, kind) {
            (false, _) => ST16,
            (true, 1) => LD16,
            (true, 2) => LDS8,
            _ => LDS16,
        };
        self.access(op >> 28, Access { pre, up, wb: wb || !pre, load, rn, rd, offset, f }, pc);
    }

    /// Call the stub for a `kind` of access at the address in r0 (see [`Stubs`]).
    fn stub(&mut self, kind: usize, pc: u32) {
        self.a.put(0xE1A0_3C20); // mov r3, r0, lsr #24
        self.a.mov_imm(12, self.table + kind as u32 * 1024);
        self.a.put(0xE79C_C103); // ldr r12, [r12, r3, lsl #2]
        self.a.put(0xE12F_FF3C); // blx r12
        // Where it comes back to: a slow access looks itself up by it.
        self.sites.push((self.a.here(), pc, self.cycles));
    }

    /// A block transfer (LDM, STM; Thumb's PUSH and POP), when it is a plain one.
    fn multiple(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let cond = op >> 28;
        let (pre, up, user, wb, load) =
            (op & (1 << 24) != 0, op & (1 << 23) != 0, op & (1 << 22) != 0, op & (1 << 21) != 0, op & (1 << 20) != 0);
        let rn = (op >> 16) & 15;
        let list = op & 0xFFFF;
        if user || list == 0 || rn == 15 || list & (1 << rn) != 0 || (!load && list & (1 << 15) != 0) {
            return self.interp(fallback.0, fallback.1);
        }
        let n = list.count_ones();
        let skip = (cond != AL).then(|| self.a.branch_hole(cond ^ 1));
        let a = &mut self.a;
        a.load_reg(4, rn, pc);
        // r5: the first address, made a word's.
        let first = match (up, pre) {
            (true, true) => Some((0xE284_5000, 4)), // add r5, r4, #4
            (true, false) => None,
            (false, true) => Some((0xE244_5000, n * 4)), // sub r5, r4, #4n
            (false, false) => Some((0xE244_5000, n * 4 - 4)),
        };
        match first {
            Some((op, by)) => a.put(op | imm12(by).unwrap()),
            None => a.mov(5, 4),
        }
        a.put(0xE3C5_5003); // bic r5, r5, #3
        if wb {
            let move_by = if up { 0xE284_0000 } else { 0xE244_0000 }; // add/sub r0, r4, #4n
            a.put(move_by | imm12(n * 4).unwrap());
            a.store_reg(AL, 0, rn);
        }
        for i in 0..16 {
            if list & (1 << i) == 0 {
                continue;
            }
            self.a.mov(0, 5);
            if load {
                self.stub(LD32, pc);
                if i != 15 {
                    self.a.store_reg(AL, 0, i);
                }
            } else {
                self.a.load_reg(1, i, pc);
                self.stub(ST32, pc);
            }
            self.a.put(0xE285_5004); // add r5, r5, #4
        }
        if load {
            self.cycles += 1;
        }
        if load && list & (1 << 15) != 0 {
            let (thumb, cycles) = (self.thumb, self.cycles);
            self.a.exit_dynamic(0, thumb, cycles);
            if cond == AL {
                self.done = true;
            }
        } else {
            self.after_data(self.next_of(pc));
            if !load {
                self.stop_after_store(pc);
            }
        }
        if let Some(s) = skip {
            self.a.land(s);
        }
    }

    fn access(&mut self, cond: u32, m: Access, pc: u32) {
        let skip = (cond != AL).then(|| self.a.branch_hole(cond ^ 1));
        self.a.load_reg(0, m.rn, pc);
        // The address moved by the offset, into r4.
        let (add, sub) = (0xE080_0000u32, 0xE040_0000u32);
        let op = if m.up { add } else { sub };
        match m.offset {
            Offset::Imm(n) => match imm12(n) {
                Some(imm) => self.a.put(op | 1 << 25 | 4 << 12 | imm),
                None => {
                    self.a.mov_imm(1, n);
                    self.a.put(op | 4 << 12 | 1);
                }
            },
            Offset::Shifted(rm, shift) => {
                self.a.load_reg(1, rm, pc);
                self.a.put(op | 4 << 12 | shift | 1);
            }
        }
        let addr = if m.pre { 4 } else { 0 };
        if !m.load {
            // r15 stored is one instruction further on.
            self.a.load_reg(2, m.rd, pc.wrapping_add(4));
        }
        // To the stub for this kind of access and this region (see [`Stubs`]): the address
        // in r0, a value stored in r1.
        if !m.load {
            self.a.mov(1, 2);
        }
        if addr != 0 {
            self.a.mov(0, addr);
        }
        self.stub(m.f, pc);
        if m.wb {
            self.a.store_reg(AL, 4, m.rn);
        }
        if m.load {
            self.cycles += 1;
            if m.rd == 15 {
                let thumb = self.thumb;
                // A load to r15 always goes, whatever the condition: it was checked above.
                let cycles = self.cycles;
                self.a.exit_dynamic(0, thumb, cycles);
                if cond == AL {
                    self.done = true;
                }
            } else {
                self.a.store_reg(AL, 0, m.rd);
                self.after_data(self.next_of(pc));
            }
        } else {
            self.after_data(self.next_of(pc));
            self.stop_after_store(pc);
        }
        if let Some(s) = skip {
            self.a.land(s);
        }
    }

    /// After a store: if it wrote over code (or to an I/O register, which may start DMA or
    /// let an interrupt in), leave for the dispatcher at the next instruction, which may
    /// be the code just written (the console's pipeline has not fetched it yet). The
    /// game's flags are in the reader's, so this goes by a jump worked out, not a compare.
    fn stop_after_store(&mut self, pc: u32) {
        let next = self.next_of(pc);
        let cycles = self.cycles;
        let a = &mut self.a;
        a.put(0xE5D0_C000 | BUS << 16 | off_stop()); // ldrb r12, [bus, #stop]
        a.put(0xE08F_F10C); // add pc, pc, r12, lsl #2: on to the jump, or past it
        a.put(0xE1A0_0000); // nop (not run)
        let go_on = a.branch_hole(AL);
        a.exit_to(next, cycles);
        a.land(go_on);
    }

    /// The instruction after the one whose r15 reads as `pc`.
    fn next_of(&self, pc: u32) -> u32 {
        pc.wrapping_sub(if self.thumb { 2 } else { 4 })
    }

    /// A Thumb instruction at `at`; `next` is the halfword after it. Gives how many
    /// halfwords it took (2 for both halves of a BL).
    fn thumb(&mut self, op: u16, next: u16, at: u32) -> u32 {
        let pc = at.wrapping_add(4);
        let fallback = (op as u32, at);
        match thumb_as_arm(op, next, at, self.bus) {
            Thumb::Arm(arm, pc) => self.arm(arm, at, pc, fallback),
            Thumb::Const(rd, v, cycles) => {
                self.cycles += cycles;
                self.a.mov_imm(0, v);
                self.a.store_reg(AL, 0, rd);
                // A constant read from the cartridge: the bus carried data.
                if cycles > 0 {
                    self.after_data(at.wrapping_add(2));
                }
            }
            Thumb::Branch(cond, target) => self.cond_exit(cond, |b| {
                let cycles = b.cycles + b.refill(target);
                b.leave(target, cycles);
            }),
            Thumb::Call(target, ret) => {
                self.a.mov_imm(0, ret);
                self.a.store_reg(AL, 0, 14);
                self.cycles += self.bus.code_cost(at, true);
                let cycles = self.cycles + self.refill(target);
                self.leave(target, cycles);
                self.done = true;
                return 2;
            }
            Thumb::Bx(rm) => {
                self.a.load_reg(4, rm, pc);
                self.a.exit_bx(self.cycles);
                self.done = true;
            }
            Thumb::Interp => self.interp(op as u32, at),
        }
        1
    }
}

enum Offset {
    Imm(u32),
    /// A register shifted by a constant (bits 11 to 5 of the instruction).
    Shifted(u32, u32),
}

struct Access {
    pre: bool,
    up: bool,
    wb: bool,
    load: bool,
    rn: u32,
    rd: u32,
    offset: Offset,
    /// The kind of access: [`LD32`] and on.
    f: usize,
}

/// An immediate operand for `n`, where one can say it.
fn imm12(n: u32) -> Option<u32> {
    (0..16).find_map(|r| {
        let v = n.rotate_left(r * 2);
        (v < 256).then_some(r << 8 | v)
    })
}

// The kinds of access, each with a table of stubs by region.
const LD32: usize = 0;
const LD16: usize = 1;
const LD8: usize = 2;
const LDS8: usize = 3;
const LDS16: usize = 4;
const ST32: usize = 5;
const ST16: usize = 6;
const ST8: usize = 7;
const KINDS: usize = 8;

/// The bus's functions for each kind of access.
fn helper(kind: usize) -> usize {
    [
        ld32 as *const () as usize,
        ld16 as *const () as usize,
        ld8 as *const () as usize,
        lds8 as *const () as usize,
        lds16 as *const () as usize,
        st32 as *const () as usize,
        st16 as *const () as usize,
        st8 as *const () as usize,
    ][kind]
}

/// Room at the start of the code memory for the stubs.
const STUB_ROOM: usize = 4096;

/// The code a block calls for a memory access, by the kind of access and the address's top
/// byte: the address in r0, a value to store in r1, a value loaded back in r0; the reader's
/// flags kept. The work memories are read and written there and then, their clocks counted
/// in r8 (a write to a page code was made from goes the slow way); everything else goes to
/// the bus (the slow way), its flags kept across the call.
struct Stubs {
    /// Where the stubs are for, by kind then top byte: the table blocks read.
    table: Box<[u32; KINDS * 256]>,
    /// The memories they were made for: the work memories and the code-page marks.
    made_for: Option<(usize, usize, usize)>,
}

impl Stubs {
    fn make(&mut self, exec: &mut exec::Memory, bus: &Bus) {
        let ewram = bus.ewram_ptr() as u32;
        let iwram = bus.iwram_ptr() as u32;
        let pages = bus.code_pages.as_ptr() as u32;
        let mut w: Vec<u32> = Vec::new();
        // The slow ways: the bus's own function, the flags kept.
        let mut slow = [0usize; KINDS];
        for (k, s) in slow.iter_mut().enumerate() {
            *s = w.len() * 4;
            w.extend([
                0xE92D_4010, // push {r4, lr}
                0xE10F_4000, // mrs r4, cpsr
                // The clocks of the blocks run so far, and where this access returns to.
                0xE086_C000 | EXTRA, // add r12, r6, r8
                0xE580_C000 | BUS << 16 | off_pending(), // str r12, [bus, #pending]
                0xE1A0_300E, // mov r3, lr
                0xE1A0_2001, // mov r2, r1
                0xE1A0_1000, // mov r1, r0
                0xE1A0_0000 | BUS, // mov r0, r9
                0xE59F_C008, // ldr r12, [pc, #8]
                0xE12F_FF3C, // blx r12
                0xE128_F004, // msr cpsr_f, r4
                0xE8BD_8010, // pop {r4, pc}
                helper(k) as u32,
            ]);
        }
        // The quick ways, for each work memory: (shift keeping the offset, base, first page,
        // clocks of a halfword, clocks of a word).
        let mems = [(14, ewram, 0, bus.read_cost16(0x0200_0000), bus.read_cost32(0x0200_0000)),
            (17, iwram, 1024, bus.read_cost16(0x0300_0000), bus.read_cost32(0x0300_0000))];
        let mut quick = [[0usize; KINDS]; 2];
        for (m, &(sh, base, first, c16, c32)) in mems.iter().enumerate() {
            for (k, q) in quick[m].iter_mut().enumerate() {
                if k == LDS16 {
                    // Rare: the slow way.
                    *q = slow[k];
                    continue;
                }
                *q = w.len() * 4;
                let clocks = if k == LD32 || k == ST32 { c32 } else { c16 };
                let align = match k {
                    LD32 | ST32 => 3,
                    LD16 | LDS16 | ST16 => 1,
                    _ => 0,
                };
                // r2: the offset in the memory, made aligned.
                w.push(0xE3C0_2000 | align); // bic r2, r0, #align
                w.push(0xE1A0_2002 | sh << 7); // mov r2, r2, lsl #sh
                w.push(0xE1A0_2022 | sh << 7); // mov r2, r2, lsr #sh
                let lit_at = |w: &Vec<u32>, lit: usize| (lit - (w.len() + 2)) as u32 * 4;
                match k {
                    LD32 | LD16 | LD8 | LDS8 => {
                        // ldr r12, [pc, #base]: the literal after this stub's 6 more words.
                        let n = if k == LD8 || k == LDS8 { 4 } else { 7 };
                        let lit = w.len() + n;
                        w.push(0xE59F_C000 | lit_at(&w, lit));
                        match k {
                            LD32 | LD16 => {
                                w.push(if k == LD32 { 0xE79C_1002 } else { 0xE19C_10B2 }); // ldr(h) r1, [r12, r2]
                                w.push(0xE200_3000 | align); // and r3, r0, #align
                                w.push(0xE1A0_3183); // mov r3, r3, lsl #3
                                w.push(0xE1A0_0371); // mov r0, r1, ror r3
                            }
                            LD8 => w.push(0xE7DC_0002),  // ldrb r0, [r12, r2]
                            _ => w.push(0xE19C_00D2),    // ldrsb r0, [r12, r2]
                        }
                        w.push(0xE288_8000 | clocks); // add r8, r8, #clocks
                        w.push(0xE12F_FF1E); // bx lr
                        debug_assert_eq!(w.len(), lit);
                        w.push(base);
                    }
                    _ => {
                        // A write: first whether code was made from its page.
                        let lit = w.len() + 10;
                        w.push(0xE59F_C000 | lit_at(&w, lit)); // ldr r12, [pc, #pages]
                        w.push(0xE7DC_3422); // ldrb r3, [r12, r2, lsr #8]
                        w.push(0xE08F_F103); // add pc, pc, r3, lsl #2
                        w.push(0xE1A0_0000); // nop
                        w.push(0xEA00_0000); // b quick (the next word but one)
                        let to_slow = w.len();
                        w.push(0); // b slow
                        w.push(0xE59F_C000 | lit_at(&w, lit + 1)); // ldr r12, [pc, #base]
                        w.push(match k {
                            ST32 => 0xE78C_1002, // str r1, [r12, r2]
                            ST16 => 0xE18C_10B2, // strh r1, [r12, r2]
                            _ => 0xE7CC_1002,    // strb r1, [r12, r2]
                        });
                        w.push(0xE288_8000 | clocks); // add r8, r8, #clocks
                        w.push(0xE12F_FF1E); // bx lr
                        debug_assert_eq!(w.len(), lit);
                        w.push(pages + first);
                        w.push(base);
                        w[to_slow] = branch(to_slow * 4, slow[k]);
                    }
                }
            }
        }
        assert!(w.len() * 4 <= STUB_ROOM);
        exec.write(0, &w);
        let start = exec.at(0) as u32;
        for k in 0..KINDS {
            for top in 0..256 {
                let at = match top {
                    2 => quick[0][k],
                    3 => quick[1][k],
                    _ => slow[k],
                };
                self.table[k * 256 + top] = start + at as u32;
            }
        }
        self.made_for = Some((ewram as usize, iwram as usize, pages as usize));
    }
}

/// A Thumb instruction as the ARM instruction that does the same, where there is one.
fn thumb_as_arm(op: u16, next: u16, at: u32, bus: &Bus) -> Thumb {
    let op = op as u32;
    let pc = at.wrapping_add(4);
    let (r0, r3, r6, r8) = (op & 7, (op >> 3) & 7, (op >> 6) & 7, (op >> 8) & 7);
    let arm = |a: u32| Thumb::Arm(a, pc);
    match op >> 11 {
        0..=2 => arm(0xE1B0_0000 | r0 << 12 | ((op >> 6) & 31) << 7 | (op >> 11) << 5 | r3),
        3 => {
            let code = if op & (1 << 9) != 0 { 2 } else { 4 };
            let base = 0xE010_0000 | code << 21 | r3 << 16 | r0 << 12;
            if op & (1 << 10) != 0 {
                arm(base | 1 << 25 | r6)
            } else {
                arm(base | r6)
            }
        }
        4 => arm(0xE3B0_0000 | r8 << 12 | (op & 0xFF)),
        5 => arm(0xE350_0000 | r8 << 16 | (op & 0xFF)),
        6 => arm(0xE290_0000 | r8 << 16 | r8 << 12 | (op & 0xFF)),
        7 => arm(0xE250_0000 | r8 << 16 | r8 << 12 | (op & 0xFF)),
        8 if op & (1 << 10) == 0 => {
            let (rd, rs) = (r0, r3);
            let dp = |code: u32| arm(0xE010_0000 | code << 21 | rd << 16 | rd << 12 | rs);
            match (op >> 6) & 15 {
                0x0 => dp(0x0),
                0x1 => dp(0x1),
                0x2 => arm(0xE1B0_0010 | rd << 12 | rs << 8 | rd),
                0x3 => arm(0xE1B0_0030 | rd << 12 | rs << 8 | rd),
                0x4 => arm(0xE1B0_0050 | rd << 12 | rs << 8 | rd),
                0x5 => dp(0x5),
                0x6 => dp(0x6),
                0x7 => arm(0xE1B0_0070 | rd << 12 | rs << 8 | rd),
                0x8 => arm(0xE110_0000 | rd << 16 | rs),
                0x9 => arm(0xE270_0000 | rs << 16 | rd << 12),
                0xA => arm(0xE150_0000 | rd << 16 | rs),
                0xB => arm(0xE170_0000 | rd << 16 | rs),
                0xC => dp(0xC),
                0xD => arm(0xE010_0090 | rd << 16 | rd << 8 | rs),
                0xE => dp(0xE),
                _ => arm(0xE1F0_0000 | rd << 12 | rs),
            }
        }
        8 => {
            let rd = r0 | (op >> 4) & 8;
            let rs = (op >> 3) & 15;
            match (op >> 8) & 3 {
                0 => arm(0xE080_0000 | rd << 16 | rd << 12 | rs),
                1 => arm(0xE150_0000 | rd << 16 | rs),
                2 => arm(0xE1A0_0000 | rd << 12 | rs),
                _ => Thumb::Bx(rs),
            }
        }
        9 => {
            let addr = (pc & !3).wrapping_add((op & 0xFF) * 4);
            match bus.peek_rom32(addr) {
                // A constant in the cartridge never changes: known now.
                Some(v) => Thumb::Const(r8, v, 1 + bus.read_cost32(addr)),
                None => Thumb::Arm(0xE59F_0000 | r8 << 12 | ((op & 0xFF) * 4), pc & !3),
            }
        }
        10 | 11 => {
            let base = match (op >> 9) & 7 {
                0 => 0xE780_0000,
                1 => 0xE180_00B0,
                2 => 0xE7C0_0000,
                3 => 0xE190_00D0,
                4 => 0xE790_0000,
                5 => 0xE190_00B0,
                6 => 0xE7D0_0000,
                _ => 0xE190_00F0,
            };
            arm(base | r3 << 16 | r0 << 12 | r6)
        }
        12..=15 => {
            let byte = op & (1 << 12) != 0;
            let off = ((op >> 6) & 31) * if byte { 1 } else { 4 };
            let base = match (byte, op & (1 << 11) != 0) {
                (false, false) => 0xE580_0000,
                (false, true) => 0xE590_0000,
                (true, false) => 0xE5C0_0000,
                (true, true) => 0xE5D0_0000,
            };
            arm(base | r3 << 16 | r0 << 12 | off)
        }
        16 | 17 => {
            let off = ((op >> 6) & 31) * 2;
            let base = if op & (1 << 11) != 0 { 0xE1D0_00B0 } else { 0xE1C0_00B0 };
            arm(base | r3 << 16 | r0 << 12 | (off >> 4) << 8 | (off & 15))
        }
        18 | 19 => {
            let base = if op & (1 << 11) != 0 { 0xE59D_0000 } else { 0xE58D_0000 };
            arm(base | r8 << 12 | ((op & 0xFF) * 4))
        }
        20 => Thumb::Const(r8, (pc & !3).wrapping_add((op & 0xFF) * 4), 0),
        21 => arm(0xE28D_0F00 | r8 << 12 | (op & 0xFF)),
        22 | 23 if op & 0x0600 == 0x0400 => {
            let (list, extra) = (op & 0xFF, op & 0x100);
            if op & (1 << 11) == 0 {
                arm(0xE92D_0000 | list | extra << 6) // push: stmdb sp!, {list, lr}
            } else {
                arm(0xE8BD_0000 | list | extra << 7) // pop: ldmia sp!, {list, pc}
            }
        }
        24 => arm(0xE8A0_0000 | r8 << 16 | (op & 0xFF)),
        25 => arm(0xE8B0_0000 | r8 << 16 | (op & 0xFF)),
        22 | 23 if op & 0x0F00 == 0 => {
            let base = if op & 0x80 != 0 { 0xE24D_DF00 } else { 0xE28D_DF00 };
            arm(base | (op & 0x7F))
        }
        26 | 27 => match (op >> 8) & 15 {
            14 | 15 => Thumb::Interp,
            cond => Thumb::Branch(cond, pc.wrapping_add(((op & 0xFF) as i8 as i32 * 2) as u32)),
        },
        28 => Thumb::Branch(AL, pc.wrapping_add((((op & 0x7FF) << 21) as i32 >> 20) as u32)),
        30 if next >> 11 == 31 => {
            let lr = pc.wrapping_add((((op & 0x7FF) << 21) as i32 >> 9) as u32);
            Thumb::Call(lr.wrapping_add(((next & 0x7FF) as u32) << 1), at.wrapping_add(4) | 1)
        }
        30 => Thumb::Const(14, pc.wrapping_add((((op & 0x7FF) << 21) as i32 >> 9) as u32), 0),
        _ => Thumb::Interp,
    }
}

/// Watching a block for a wait: a loop back to its own start that only reads memory and
/// works on what it read, with nothing carried from one time round to the next. Such a loop
/// does the same each time round until something outside it changes, which only happens at
/// the bus's next event: the dispatcher skips to that.
struct Wait {
    ok: bool,
    /// Registers written so far, and those read before being written.
    written: u16,
    read_first: u16,
    /// The flags: 0 not set, 1 N and Z set, 2 all set.
    flags: u8,
}

impl Wait {
    fn read(&mut self, r: u32) {
        if r != 15 && self.written & (1 << r) == 0 {
            self.read_first |= 1 << r;
        }
    }

    fn write(&mut self, r: u32) {
        if r == 15 {
            self.ok = false;
        }
        self.written |= 1 << r;
    }

    /// An ARM instruction in the body.
    fn arm(&mut self, op: u32) {
        if op >> 28 != AL {
            self.ok = false;
            return;
        }
        let imm = op & (1 << 25) != 0;
        let (rn, rd) = ((op >> 16) & 15, (op >> 12) & 15);
        match (op >> 25) & 7 {
            0 | 1 if imm || op & 0x90 != 0x90 => {
                let code = (op >> 21) & 15;
                let s = op & (1 << 20) != 0;
                if matches!(code, 5..=7) || (!s && (8..=11).contains(&code)) {
                    self.ok = false;
                    return;
                }
                if !matches!(code, 0xD | 0xF) {
                    self.read(rn);
                }
                if !imm {
                    self.read(op & 15);
                    if op & 0x10 != 0 {
                        self.read((op >> 8) & 15);
                    }
                }
                if !(8..=11).contains(&code) {
                    self.write(rd);
                }
                if s {
                    self.flags = if matches!(code, 2..=4 | 10 | 11) { 2 } else { 1 };
                }
            }
            0 => {
                // A halfword load, without writing the address back.
                let load = op & (1 << 20) != 0;
                if !load || op & (1 << 21) != 0 || op & (1 << 24) == 0 || (op >> 5) & 3 == 0 {
                    self.ok = false;
                    return;
                }
                self.read(rn);
                if op & (1 << 22) == 0 {
                    self.read(op & 15);
                }
                self.write(rd);
            }
            2 | 3 => {
                let load = op & (1 << 20) != 0;
                if !load || op & (1 << 21) != 0 || op & (1 << 24) == 0 || (imm && op & 0x10 != 0) {
                    self.ok = false;
                    return;
                }
                self.read(rn);
                if imm {
                    self.read(op & 15);
                }
                self.write(rd);
            }
            _ => self.ok = false,
        }
    }

    /// The branch ending the body, on `cond`, to `target`: whether the block is a wait.
    fn ends(&self, cond: u32, target: u32, start: u32) -> bool {
        let flags_ok = match cond {
            AL => true,
            0..=5 => self.flags != 1 || cond < 2 || matches!(cond, 4 | 5),
            _ => self.flags != 1,
        };
        self.ok && target == start && flags_ok && self.read_first & self.written == 0
    }
}

/// A block made: the reader's code, where the guest code ends, and the branches to other
/// blocks to put in.
pub struct Made {
    pub asm: Asm,
    pub end: u32,
    links: Vec<(usize, u32)>,
    sites: Vec<(usize, u32, u32)>,
}

/// Make the block of guest code at `pc` (in Thumb state if `thumb`).
pub fn compile(bus: &Bus, pc: u32, thumb: bool, table: u32) -> Made {
    let mut b = Block { a: Asm::default(), bus, table, thumb, cycles: 0, done: false, start: pc, wait: false, links: Vec::new(), sites: Vec::new() };
    let mut w = Wait { ok: true, written: 0, read_first: 0, flags: 0 };
    b.a.prologue();
    let mut at = pc;
    let mut n = 0;
    while n < MOST && !b.done {
        b.cycles += bus.code_cost(at, thumb);
        if thumb {
            let (op, next) = (bus.peek16(at), bus.peek16(at.wrapping_add(2)));
            match thumb_as_arm(op, next, at, bus) {
                Thumb::Arm(arm, _) => w.arm(arm),
                Thumb::Const(rd, _, _) => w.write(rd),
                Thumb::Branch(cond, target) => {
                    b.wait = w.ends(cond, target, pc);
                    w.ok = false;
                }
                _ => w.ok = false,
            }
            let took = b.thumb(op, next, at);
            b.wait = false;
            at = at.wrapping_add(2 * took);
        } else {
            let op = bus.peek32(at);
            if op >> 25 & 7 == 5 && op & (1 << 24) == 0 && op >> 28 != 0xF {
                let target = at.wrapping_add(8).wrapping_add(((op << 8) as i32 >> 6) as u32);
                b.wait = w.ends(op >> 28, target, pc);
                w.ok = false;
            } else {
                w.arm(op);
            }
            b.arm(op, at, at.wrapping_add(8), (op, at));
            b.wait = false;
            at = at.wrapping_add(4);
        }
        n += 1;
    }
    if !b.done {
        let cycles = b.cycles;
        b.leave(at, cycles);
    }
    Made { asm: b.a, end: at, links: b.links, sites: b.sites }
}

/// The recompiled blocks and the memory they run from.
pub struct Jit {
    exec: exec::Memory,
    stubs: Stubs,
    used: usize,
    /// Each block's start (with bit 0 set in Thumb state) and where its code is.
    blocks: HashMap<u32, usize, Fx>,
    /// The blocks made from each page of work memory.
    pages: Vec<Vec<u32>>,
    /// The branches made to each block (by its start, with bit 0 set in Thumb state): where
    /// they are, and the block they are in. They go to the block while it is there and
    /// trusted, from a trusted block; else back to the dispatcher.
    incoming: HashMap<u32, Vec<(usize, u32)>, Fx>,
    /// Each block's own branches to others: where, and the target.
    outgoing: HashMap<u32, Vec<(usize, u32)>, Fx>,
    /// Check each block against the interpreter the first time it runs (see
    /// `Gba::step`): until then it is not trusted, and goes on to no other block.
    pub verify: bool,
    /// The blocks checked (or, without checking, all).
    trusted: std::collections::HashSet<u32, Fx>,
    /// Blocks that came out unlike the interpreter: always interpreted.
    bad: std::collections::HashSet<u32, Fx>,
    /// What came out unlike, to be written down by the front end.
    pub log: Vec<String>,
    /// The guest code each block of work memory was made from, to see whether a write
    /// near it changed it.
    sources: HashMap<u32, Vec<u16>, Fx>,
    /// The slow accesses' places in the blocks (see `at_site`).
    sites: Sites,
}

/// The guest code from `start` to `end`, as halfwords.
fn source(bus: &Bus, start: u32, end: u32) -> Vec<u16> {
    (start..end).step_by(2).map(|a| bus.peek16(a)).collect()
}

/// A quick hash for addresses.
#[derive(Default, Clone, Copy)]
pub struct Fx;

impl std::hash::BuildHasher for Fx {
    type Hasher = FxHasher;
    fn build_hasher(&self) -> FxHasher {
        FxHasher(0)
    }
}

pub struct FxHasher(u64);

impl std::hash::Hasher for FxHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(5) ^ *b as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    fn write_u32(&mut self, v: u32) {
        self.0 = (v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// Room for code: 16 MB.
const ROOM: usize = 16 << 20;

/// Whether code at `pc` is made into blocks: in the cartridge or work memory.
pub fn compiles(pc: u32) -> bool {
    matches!(pc >> 24, 2 | 3 | 8..=0xD)
}

type Entry = extern "C" fn(*mut Cpu, *mut Bus) -> u32;

impl Jit {
    pub fn new() -> Option<Jit> {
        let exec = exec::Memory::new(ROOM)?;
        let stubs = Stubs { table: Box::new([0; KINDS * 256]), made_for: None };
        Some(Jit {
            exec,
            stubs,
            used: STUB_ROOM,
            blocks: HashMap::with_hasher(Fx),
            pages: vec![Vec::new(); crate::bus::CODE_PAGES],
            incoming: Default::default(),
            outgoing: Default::default(),
            verify: std::env::var_os("INKBOY_GBA_CHECK").is_some(),
            trusted: Default::default(),
            bad: Default::default(),
            log: Vec::new(),
            sources: Default::default(),
            sites: Default::default(),
        })
    }

    /// Throw away every block.
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.incoming.clear();
        self.outgoing.clear();
        self.trusted.clear();
        self.sources.clear();
        self.sites.clear();
        self.used = STUB_ROOM;
        self.pages.iter_mut().for_each(|p| p.clear());
    }

    /// Throw away the blocks made from pages that were written to.
    pub fn forget(&mut self, bus: &mut Bus) {
        if bus.waits_changed {
            bus.waits_changed = false;
            self.clear();
            bus.code_pages.fill(false);
            bus.dirty.clear();
            return;
        }
        while let Some(p) = bus.dirty.pop() {
            let p = p as usize;
            let mut kept = Vec::new();
            for key in std::mem::take(&mut self.pages[p]) {
                let Some(code) = self.sources.get(&key) else { continue };
                let start = key & !1;
                // Data written next to code is common: the code itself stays.
                if *code == source(bus, start, start + code.len() as u32 * 2) {
                    kept.push(key);
                } else {
                    self.blocks.remove(&key);
                    self.sources.remove(&key);
                    self.trusted.remove(&key);
                    // New code there may be right where the old was not.
                    self.bad.remove(&key);
                    // Branches to it go back to the dispatcher, as when they were made.
                    for &(site, _) in self.incoming.get(&key).into_iter().flatten() {
                        self.exec.write(site, &[branch(site, site + 4)]);
                    }
                }
            }
            if !kept.is_empty() {
                bus.code_pages[p] = true;
            }
            self.pages[p] = kept;
        }
    }

    /// Run the block at the processor's place, made first if need be; gives the clocks it
    /// took.
    pub fn run(&mut self, cpu: &mut Cpu, bus: &mut Bus) -> u32 {
        let (cycles, waited) = self.run_once(cpu, bus);
        // A wait going round again: nothing changes before the next event.
        if waited {
            bus.cycles += cycles as u64;
            bus.skip();
            return 0;
        }
        cycles
    }

    /// Whether the block at the processor's place is yet to be checked (made first if
    /// need be), or was found wrong.
    pub fn status(&mut self, bus: &mut Bus, cpu: &Cpu) -> (bool, bool) {
        let key = cpu.next | cpu.thumb() as u32;
        if self.bad.contains(&key) {
            return (false, true);
        }
        if !self.blocks.contains_key(&key) {
            self.make(bus, cpu.next, cpu.thumb(), key);
        }
        (!self.trusted.contains(&key), false)
    }

    /// The block at `key` checked: trusted (its branches to and from trusted blocks put in),
    /// or found wrong (never run again; `why` written down).
    pub fn checked(&mut self, key: u32, why: Option<String>) {
        if let Some(why) = why {
            self.bad.insert(key);
            self.log.push(why);
            return;
        }
        self.trusted.insert(key);
        let Some(&at) = self.blocks.get(&key) else { return };
        for &(site, target) in self.outgoing.get(&key).into_iter().flatten() {
            if self.trusted.contains(&target) {
                if let Some(&to) = self.blocks.get(&target) {
                    self.exec.write(site, &[branch(site, to + ENTRY)]);
                }
            }
        }
        let from: Vec<usize> = self
            .incoming
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|(_, owner)| self.trusted.contains(owner) && self.blocks.contains_key(owner))
            .map(|(site, _)| *site)
            .collect();
        for site in from {
            self.exec.write(site, &[branch(site, at + ENTRY)]);
        }
    }

    /// Run the block at the processor's place once (with what it goes on to, if trusted);
    /// gives the clocks it took, and whether it was a wait going round again (the caller
    /// skips to the next event).
    pub fn run_once(&mut self, cpu: &mut Cpu, bus: &mut Bus) -> (u32, bool) {
        let pc = cpu.next;
        let key = pc | cpu.thumb() as u32;
        let at = match self.blocks.get(&key) {
            Some(at) => *at,
            None => self.make(bus, pc, cpu.thumb(), key),
        };
        let now = (bus.ewram_ptr() as usize, bus.iwram_ptr() as usize, bus.code_pages.as_ptr() as usize);
        if self.stubs.made_for != Some(now) {
            self.stubs.make(&mut self.exec, bus);
        }
        bus.stop = false;
        // What a read of nothing gives: near enough, the code where the block starts.
        bus.prefetch = pc.wrapping_add(if cpu.thumb() { 4 } else { 8 });
        bus.prefetch_thumb = cpu.thumb();
        let f: Entry = unsafe { std::mem::transmute(self.exec.at(at)) };
        SITES.with(|s| s.set(&self.sites));
        let back = f(cpu, bus);
        SITES.with(|s| s.set(std::ptr::null()));
        // What the stubs' slow ways noted is counted already, in the blocks.
        bus.nonseq = false;
        let mut cycles = back & !(REFILL | WAITED);
        if back & REFILL != 0 {
            cycles += bus.refill_cost(cpu.next, cpu.thumb());
        }
        (cycles, back & WAITED != 0)
    }

    fn make(&mut self, bus: &mut Bus, pc: u32, thumb: bool, key: u32) -> usize {
        let made = compile(bus, pc, thumb, self.stubs.table.as_ptr() as u32);
        let bytes = made.asm.w.len() * 4;
        if self.used + bytes > ROOM {
            self.clear();
        }
        let at = self.used;
        self.exec.write(at, &made.asm.w);
        let thumb_bit = thumb;
        for &(word, r15, cycles) in &made.sites {
            let ret = self.exec.at(at + word * 4) as u32;
            self.sites.insert(ret, (r15, cycles, thumb_bit));
        }
        self.used += bytes.next_multiple_of(16);
        self.blocks.insert(key, at);
        // Its branches to other blocks, put in once both ends are trusted (see `checked`).
        let mut out = Vec::new();
        for (word, target) in made.links {
            let site = at + word * 4;
            self.incoming.entry(target).or_default().push((site, key));
            out.push((site, target));
        }
        self.outgoing.insert(key, out);
        if !self.verify {
            self.checked(key, None);
        }
        // Work memory the block came from: a write there throws it away.
        if code_page(pc).is_some() {
            self.sources.insert(key, source(bus, pc, made.end));
        }
        let mut a = pc & !0xFF;
        while a < made.end {
            if let Some(p) = code_page(a) {
                self.pages[p].push(key);
                bus.code_pages[p] = true;
            }
            a = a.wrapping_add(0x100);
        }
        at
    }
}

#[cfg(target_arch = "arm")]
mod exec {
    /// Memory code can be written to and run from.
    pub struct Memory {
        base: *mut u8,
    }

    unsafe impl Send for Memory {}

    impl Memory {
        pub fn new(len: usize) -> Option<Memory> {
            let base = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            (base != libc::MAP_FAILED).then_some(Memory { base: base as *mut u8 })
        }

        pub fn write(&mut self, at: usize, words: &[u32]) {
            unsafe {
                let p = self.base.add(at) as *mut u32;
                std::ptr::copy_nonoverlapping(words.as_ptr(), p, words.len());
                // The processor's caches hold the old bytes: make it read the new.
                let start = p as usize;
                let end = start + words.len() * 4;
                libc::syscall(0x0F_0002, start, end, 0);
            }
        }

        pub fn at(&self, at: usize) -> *const u8 {
            unsafe { self.base.add(at) }
        }
    }
}

#[cfg(not(target_arch = "arm"))]
mod exec {
    /// Not an ARM processor: no code is run, the interpreter is.
    pub struct Memory;

    impl Memory {
        pub fn new(_len: usize) -> Option<Memory> {
            None
        }
        pub fn write(&mut self, _at: usize, _words: &[u32]) {}
        pub fn at(&self, _at: usize) -> *const u8 {
            std::ptr::null()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game with `code` (ARM) where it starts.
    fn bus_with(code: &[u32]) -> Bus {
        let mut rom = vec![0u8; 0x200];
        for (i, w) in code.iter().enumerate() {
            rom[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        let kind = crate::save::detect(&rom);
        Bus::new(rom, crate::save::Save::new(kind, None))
    }

    #[test]
    fn a_conditional_instruction_that_sets_the_flags_stores_by_the_flags_before_it() {
        // adceqs r5, r0, r0; subnes r1, r0, #100; b .
        let bus = bus_with(&[0x00B0_5000, 0x1250_1064, 0xEAFF_FFFE]);
        let made = compile(&bus, 0x0800_0000, false, 0);
        let w = &made.asm.w;
        // Each runs whole or not at all: jumped over on the opposite condition, then the
        // instruction and the store of its result, neither asking the condition again.
        for (skip, op, store) in [
            (0x1A00_0000, 0xE0B0_3001, 0xE580_3000 | CTX << 16 | 5 * 4),
            (0x0A00_0000, 0xE250_3064, 0xE580_3000 | CTX << 16 | 4),
        ] {
            let at = w.iter().position(|x| *x == op).expect("the instruction, always run");
            assert_eq!(w[at - 1] & 0xFF00_0000, skip, "jumped over on the opposite condition");
            assert_eq!(w[at + 1], store, "its result stored whatever the flags are now");
            // The jump lands right after the store.
            assert_eq!(w[at - 1] & 0x00FF_FFFF, 1);
        }
    }
}
