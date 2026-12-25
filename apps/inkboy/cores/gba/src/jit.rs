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

/// The most in a short block: one made for where something the game sees to the clock is
/// too near for the block there to end before it. It is over sooner, so most of the way up
/// to the event is still recompiled code, and only the last of it the interpreter's. It
/// runs on into short blocks alone, and is never a wait.
const SHORT_MOST: usize = 2;

/// A short block's key: the block's, with this (no code is this high).
const SHORT: u32 = 1 << 31;

/// How near something the game sees to the clock is to the code at hand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Near {
    /// The block there ends before it.
    No,
    /// The block does not; a short one may.
    Short,
    /// The interpreter's.
    Yes,
}

// The reader's registers in a block: r0 to r3, r12 and lr are for working (r0 to r3 and r12
// for calls too, which lose lr); r4, r5, r8, r9 and r11 keep the game's r0 to r4, in every
// block (see [`KEPT`]); r6 counts the clocks of the blocks run before this one (they
// run on into each other, see [`Block::leave`]) and those only known as the block runs (a
// multiply's, a quick memory access's); r10 points at the processor's registers,
// and the bus beside them (see [`bus_at`]). r7 keeps how far ahead the prefetch buffer is (the bus's `credit`), less the
// most the block's code can use ([`Asm::most`]): nothing or below, once the most is kept to
// (see [`Block::settle`]).
/// The reader's registers that keep the game's r0 to r4 while recompiled code runs: read
/// from the processor's when the dispatcher calls a block and written back when a block
/// returns to it, and around the one call that works on the processor's registers itself
/// (the interpreter's, see [`Block::interp`]). A block that runs on into another leaves
/// them where they are. They are registers a call keeps.
const KEPT: [u32; 5] = [4, 5, 8, 9, 11];
/// `ldmia r10, {r4, r5, r8, r9, r11}` and `stmia r10, {r4, r5, r8, r9, r11}`: the five at
/// once (in the order of their numbers, which is the order of the game's).
const LOAD_KEPT: u32 = 0xE89A_0B30;
const STORE_KEPT: u32 = 0xE88A_0B30;

/// The reader's register that keeps the game's `guest`, if one does.
fn kept(guest: u32) -> Option<u32> {
    KEPT.get(guest as usize).copied()
}

const CHAIN: u32 = 6;
const CTX: u32 = 10;

const AL: u32 = 0xE;

// The offsets below are written into load and store instructions, which hold twelve bits.
const _: () = {
    assert!(std::mem::offset_of!(Cpu, cpsr) < 4096);
    assert!(std::mem::offset_of!(Cpu, next) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, cycles) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, credit) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, credit_x) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, link_at) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, next_event) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, pending) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, before) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, exact_stale) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, over) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, prefetch) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, prefetch_thumb) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, nonseq) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, cut) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, run) < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, dma_at) + 4 < 4096);
    assert!(bus_at() as usize + std::mem::offset_of!(Bus, stop) < 4096);
};

fn off_cpsr() -> u32 {
    std::mem::offset_of!(Cpu, cpsr) as u32
}
fn off_next() -> u32 {
    std::mem::offset_of!(Cpu, next) as u32
}
/// Where the bus is from the processor's registers: the two are side by side in the
/// console ([`crate::Gba`]), so one pointer reaches both.
const fn bus_at() -> u32 {
    (std::mem::offset_of!(crate::Gba, bus) - std::mem::offset_of!(crate::Gba, cpu)) as u32
}
fn off_cycles() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, cycles) as u32
}
fn off_before() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, before) as u32
}
fn off_pending() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, pending) as u32
}
fn off_stop() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, stop) as u32
}
fn off_credit() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, credit) as u32
}
fn off_link_at() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, link_at) as u32
}

/// Where a field of the bus is from the processor's registers (see [`bus_at`]).
macro_rules! off_bus {
    ($f:ident) => {
        bus_at() + std::mem::offset_of!(Bus, $f) as u32
    };
}

/// Where a field of a [`Site`] is in it.
macro_rules! off_site {
    ($f:ident) => {
        std::mem::offset_of!(Site, $f) as u32
    };
}

fn off_near_at() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, near_at) as u32
}
fn off_credit_x() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, credit_x) as u32
}
fn off_alt() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, alt) as u32
}
fn off_rest() -> u32 {
    bus_at() + std::mem::offset_of!(Bus, rest) as u32
}

/// In `Bus::rest` and a site's `rest`: the block's clocks do not matter after it.
pub const NO_REST: u32 = 0xFFFF;

/// What a way out of a block does with the prefetch buffer's head start.
#[derive(Clone, Copy, PartialEq)]
enum Credit {
    /// Hands it back to the bus.
    Keep,
    /// A jump: the buffer starts again.
    Zero,
    /// The bus has it already (or the dispatcher sets it).
    Raw,
}

/// Whether reading the cartridge as data takes a clock more, by the clocks a halfword of
/// code takes and how far ahead the prefetch buffer is: when it is a clock from the end
/// of a halfword, which it finishes (see `Bus::stop_prefetch`).
static LAST_CLOCK: [[u8; 73]; 10] = {
    let mut t = [[0u8; 73]; 10];
    let mut s = 1;
    while s < 10 {
        let mut c = 0;
        while c < 73 {
            t[s][c] = (c < 8 * s && c % s == s - 1) as u8;
            c += 1;
        }
        s += 1;
    }
    t
};

/// Where a block's code is entered from another block: after the prologue's first seven
/// words, which only the dispatcher's call needs.
const ENTRY: usize = 28;

/// An ARM branch at `from` to `to` (byte places in the code memory).
fn branch(from: usize, to: usize) -> u32 {
    0xEA00_0000 | ((to as i32 - from as i32 - 8) >> 2) as u32 & 0x00FF_FFFF
}

/// The reader's ARM code for one block, as words.
#[derive(Default)]
pub struct Asm {
    pub w: Vec<u32>,
    /// The most clocks the prefetch buffer can be ahead by for the block's code; nothing
    /// if its code does not come through the buffer.
    most: u32,
    /// The game's register each of the reader's r0 to r3 holds a copy of just now (0:
    /// none; the game's r0 is kept in a register of its own and never copied). A load of
    /// it there again is left out. Stores are never put off: memory is always right.
    holds: [u8; 4],
}

impl Asm {
    fn put(&mut self, op: u32) {
        self.clobber(op);
        self.w.push(op);
    }

    /// Nothing is known of r0 to r3: here is come to from elsewhere, or code not made
    /// here has run.
    fn forget(&mut self) {
        self.holds = [0; 4];
    }

    fn lose(&mut self, host: u32) {
        if host < 4 {
            self.holds[host as usize] = 0;
        } else if host == 15 {
            self.forget();
        }
    }

    /// What `op`, about to be put, does to what r0 to r3 are known to hold: a register
    /// it writes holds nothing known, a game's register it stores to is no longer copied,
    /// and anything not made out (a branch, a call, a block transfer) loses all.
    fn clobber(&mut self, op: u32) {
        let (rn, rd) = ((op >> 16) & 15, (op >> 12) & 15);
        match (op >> 25) & 7 {
            0 | 1 => {
                if op & 0x0E00_0090 == 0x0000_0090 {
                    // Multiplies, and halfword and signed transfers.
                    if rn == CTX {
                        self.forget();
                    } else {
                        self.lose(rn);
                        self.lose(rd);
                    }
                } else if op & 0x0FFF_FFD0 == 0x012F_FF10 {
                    // bx, blx
                    self.forget();
                } else if op & 0x0190_0000 == 0x0110_0000 {
                    // tst, teq, cmp, cmn: nothing written.
                } else {
                    self.lose(rd);
                }
            }
            2 | 3 => {
                let load = op & (1 << 20) != 0;
                if op & (1 << 24) == 0 || op & (1 << 21) != 0 {
                    self.lose(rn);
                }
                if load {
                    self.lose(rd);
                } else if rn == CTX {
                    // A word stored at an offset up from the processor: a register of
                    // the game's, or something else of its state.
                    let plain = op & 0x0FF0_0000 == 0x0580_0000;
                    let off = op & 0xFFF;
                    if !plain || (off < 64 && off % 4 != 0) {
                        self.forget();
                    } else if off < 64 {
                        let guest = (off / 4) as u8;
                        for h in &mut self.holds {
                            if *h == guest {
                                *h = 0;
                            }
                        }
                    }
                }
            }
            _ => self.forget(),
        }
    }

    fn here(&self) -> usize {
        self.w.len()
    }

    /// A branch at `at` (made with [`branch_hole`](Self::branch_hole)) now goes here.
    fn land(&mut self, at: usize) {
        let off = (self.here() as i32 - at as i32 - 2) as u32 & 0x00FF_FFFF;
        self.w[at] |= off;
        // (Come to two ways.)
        self.forget();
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
        } else if let Some(k) = kept(guest) {
            self.mov(host, k);
        } else {
            if host < 4 {
                if self.holds[host as usize] == guest as u8 {
                    return;
                }
                if let Some(other) = self.holds.iter().position(|h| *h == guest as u8) {
                    self.mov(host, other as u32);
                    self.holds[host as usize] = guest as u8;
                    return;
                }
            }
            self.put(0xE590_0000 | CTX << 16 | host << 12 | (guest * 4));
            if host < 4 {
                self.holds[host as usize] = guest as u8;
            }
        }
    }

    fn store_reg(&mut self, cond: u32, host: u32, guest: u32) {
        match kept(guest) {
            Some(k) => self.put(cond << 28 | 0x01A0_0000 | k << 12 | host), // mov<cond> k, host
            None => {
                self.put(cond << 28 | 0x0580_0000 | CTX << 16 | host << 12 | (guest * 4));
                if cond == AL && host < 4 {
                    self.holds[host as usize] = guest as u8;
                }
            }
        }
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
        self.put(0xE3A0_0000 | CHAIN << 12); // mov r6, #0
        self.put(0xE590_7000 | CTX << 16 | off_credit()); // ldr r7, [bus, #credit]
        self.put(0xE247_7000 | self.most); // sub r7, r7, #most
        self.put(LOAD_KEPT);
        self.put(0xE590_C000 | CTX << 16 | off_cpsr()); // ldr r12, [ctx, #cpsr]
                                                        // ENTRY: another block goes on into this one here, the game's flags in r12.
                                                        // (The clocks of the blocks run before this one: a wait asks, see `Jit::run`.)
        self.put(0xE580_0000 | CHAIN << 12 | CTX << 16 | off_before()); // str r6, [bus, #before]
        self.put(0xE128_F00C); // msr cpsr_f, r12
    }

    /// Back to the dispatcher with `cycles` (and the clocks counted as it ran); the status
    /// register and where to go on are already stored. [`REFILL`] in `cycles` asks the
    /// dispatcher to count the refill of the pipeline at a place only known now.
    fn ret(&mut self, cycles: u32, credit: Credit) {
        match credit {
            Credit::Keep if self.most != 0 => {
                self.put(0xE287_E000 | self.most); // add lr, r7, #most
                self.put(0xE580_E000 | CTX << 16 | off_credit()); // str lr, [bus, #credit]
            }
            Credit::Zero => {
                self.put(0xE3A0_E000); // mov lr, #0
                self.put(0xE580_E000 | CTX << 16 | off_credit()); // str lr, [bus, #credit]
            }
            _ => {}
        }
        self.put(STORE_KEPT);
        self.mov_imm(0, cycles);
        self.put(0xE080_0000 | CHAIN); // add r0, r0, r6
        self.put(0xE8BD_9FF0); // pop {r4-r12, pc}
    }

    /// Leave for `next`, a place known now.
    fn exit_to(&mut self, next: u32, cycles: u32, credit: Credit) {
        self.store_flags();
        self.mov_imm(0, next);
        self.exit_with_r0(cycles, credit);
    }

    /// Leave for the place in r0 (aligned already).
    fn exit_with_r0(&mut self, cycles: u32, credit: Credit) {
        self.put(0xE580_0000 | CTX << 16 | off_next());
        self.ret(cycles, credit);
    }

    /// Leave for the place in `reg`, made a halfword or word as the state is.
    fn exit_dynamic(&mut self, reg: u32, thumb: bool, cycles: u32) {
        if reg != 2 {
            self.mov(2, reg);
        }
        self.store_flags();
        let mask = if thumb { 1 } else { 3 };
        self.put(0xE3C2_0000 | mask); // bic r0, r2, #mask
        self.exit_with_r0(cycles | REFILL, Credit::Raw);
    }

    /// BX: leave for the place in r2, in the state its bottom bit says.
    fn exit_bx(&mut self, cycles: u32) {
        self.store_flags();
        self.put(0xE590_1000 | CTX << 16 | off_cpsr()); // ldr r1, [ctx, #cpsr]
        self.put(0xE312_0001); // tst r2, #1
        self.put(0x1381_1020); // orrne r1, r1, #0x20
        self.put(0x03C1_1020); // biceq r1, r1, #0x20
        self.put(0x13C2_0001); // bicne r0, r2, #1
        self.put(0x03C2_0003); // biceq r0, r2, #3
        self.put(0xE580_1000 | CTX << 16 | off_cpsr()); // str r1, [ctx, #cpsr]
        self.exit_with_r0(cycles | REFILL, Credit::Raw);
    }

    /// The clocks a multiply by `r2` takes, as the console counts them, added to r6: all
    /// of them, or (`counted`: the four it takes at the most are counted already) what it
    /// takes less than those.
    fn mul_clocks(&mut self, signed: bool, counted: bool) {
        if signed {
            self.put(0xE022_CFC2); // eor r12, r2, r2, asr #31
        } else {
            self.put(0xE1A0_C002); // mov r12, r2
        }
        self.put(0xE16F_CF1C); // clz r12, r12
        self.put(0xE1A0_C1AC); // lsr r12, r12, #3: 0 to 4
        self.put(0xE04C_C12C); // sub r12, r12, r12, lsr #2: 0 to 3
        if !counted {
            self.put(0xE286_6004); // add r6, r6, #4
        }
        self.put(0xE040_000C | CHAIN << 16 | CHAIN << 12); // sub r6, r6, r12
    }
}

/// Set in the clocks a block gives back: the pipeline is refilled at the new place, whose
/// clocks the dispatcher counts.
const REFILL: u32 = 1 << 31;

/// Set in the clocks a block gives back: it was a wait, going round again.
const WAITED: u32 = 1 << 30;

/// Set in the clocks a block gives back: the bus carried data last, and what that makes
/// the next fetch cost is not counted yet (a block that goes on counts it itself).
const LATE: u32 = 1 << 29;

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

/// The slow accesses of the blocks, each one's [`Site`] at a place that stays put: its
/// call gives the stub where (in r2), so a slow access has nothing to look up.
#[derive(Default)]
struct Sites {
    rows: Vec<Vec<Site>>,
}

/// How many [`Site`]s to a row of [`Sites`].
const SITE_ROW: usize = 4096;

impl Sites {
    fn put(&mut self, site: Site) -> *const Site {
        if self.rows.last().is_none_or(|r| r.len() == SITE_ROW) {
            self.rows.push(Vec::with_capacity(SITE_ROW));
        }
        let row = self.rows.last_mut().unwrap();
        row.push(site);
        row.last().unwrap()
    }

    fn clear(&mut self) {
        self.rows.clear();
    }
}

// (Laid out as written: the cartridge's quick ways read it, see `Stubs::make`.)
#[derive(Clone, Copy)]
#[repr(C)]
struct Site {
    r15: u32,
    cycles: u32,
    thumb: bool,
    /// Its block's [`Asm::most`].
    most: u32,
    /// The clocks its instruction's fetch takes, at the most.
    fetch: u32,
    /// [`LAST`], [`SEQ`], and from bit 8 the clocks the processor works inside for after it.
    how: u32,
    /// The most clocks the rest of its block takes after its instruction, with what a
    /// quick access takes allowed for each access to come ([`NO_REST`]: no matter). A
    /// slow one that takes longer may bring the block past something the game sees to the
    /// clock: the block is left after the instruction then, a store's by the bus's `stop`
    /// (see `Block::stop_after_store`), a load's by its stub going back to `alt` instead.
    rest: u32,
    alt: u32,
    /// For the cartridge's quick ways: the row of [`LAST_CLOCK`] for its code's halfword
    /// (nothing: the slow way, as the rules are not the plain ones), the clocks more of
    /// the fetch after, and the prefetch buffer's head start after it (r7).
    last_clock: u32,
    more: u32,
    r7_after: u32,
}

/// The access is its instruction's last.
const LAST: u32 = 1;
/// The fetch after it is of the instruction that follows (no jump).
const SEQ: u32 = 2;

/// A slow access, made at its time: the clocks counted so far in the blocks (that the bus
/// has not yet) are added around it, and what open bus shows is the code at its place.
fn at_site<R>(bus: &mut Bus, site: *const Site, addr: u32, f: impl FnOnce(&mut Bus) -> R) -> R {
    bus.sample = bus.sample.wrapping_add(1);
    // One in sixteen is timed whole; one in sixty-four, only its finding where it was
    // called from; another, only the bus's own part. (Reading the clock is dear.)
    let part = bus.sample & 63;
    if part & 15 != 0 || !bus.timed {
        return at_site_untimed(bus, site, addr, f, part);
    }
    let t = std::time::Instant::now();
    let v = at_site_untimed(bus, site, addr, f, part);
    bus.spent[1] += t.elapsed().as_nanos() as u64 * 16;
    v
}

fn at_site_untimed<R>(
    bus: &mut Bus,
    site: *const Site,
    addr: u32,
    f: impl FnOnce(&mut Bus) -> R,
    part: u32,
) -> R {
    // (Its block's own, there as long as the block is.)
    let site = unsafe { &*site };
    bus.tally[2] = bus.tally[2].wrapping_add(1);
    // Which kind it was: the cartridge, a register, video memory, or anything else.
    let kind = match addr >> 24 {
        0x08..=0x0D => 5,
        0x04 => 6,
        0x05..=0x07 => 7,
        _ => 8,
    };
    bus.tally[kind] = bus.tally[kind].wrapping_add(1);
    bus.prefetch = site.r15;
    bus.prefetch_thumb = site.thumb;
    let pending = site.cycles.wrapping_add(bus.pending) as u64;
    if site.most != 0 {
        bus.credit = (bus.credit_x + site.most as i32).max(0) as u32;
    }
    bus.cycles += pending;
    if addr >> 24 == 4 && bus.cycles >= bus.due_at() + site.fetch as u64 {
        // An I/O register: what was due before this instruction began has happened by
        // now on the console (a new line, a timer gone round), and it reads so. Nothing
        // the game sees to the clock is among it: blocks stop short of that.
        bus.cycles -= site.fetch as u64;
        bus.events();
        bus.cycles += site.fetch as u64;
    }
    let t = (part == 42 && bus.timed).then(std::time::Instant::now);
    let v = f(bus);
    if let Some(t) = t {
        bus.spent[7] += t.elapsed().as_nanos() as u64 * 64;
    }
    let mut after = 0;
    if std::mem::take(&mut bus.cut) && site.most != 0 && site.how & (LAST | SEQ) == LAST | SEQ {
        // The cartridge read as data: the fetch after is a nonsequential one (the block
        // counted a sequential one), and the buffer has nothing by then, whatever the
        // processor does inside meanwhile.
        bus.cycles += bus.nonseq_more(site.r15, site.thumb) as u64;
        bus.credit = 0;
        after = (site.how >> 8) as i32;
    }
    if site.how & LAST != 0 {
        bus.run = 1;
    }
    if site.most != 0 {
        bus.credit_x = bus.credit as i32 - site.most as i32 - after;
    }
    if site.rest != NO_REST {
        if bus.exact_stale {
            bus.set_exact();
        }
        let over = bus.cycles + site.rest as u64 > bus.exact_at;
        if site.alt == 0 {
            bus.stop |= over;
        } else if site.how & LAST == 0 {
            bus.over |= over;
        } else if std::mem::take(&mut bus.over) || over {
            bus.alt = site.alt;
        }
    }
    bus.cycles -= pending;
    bus.relink();
    v
}

extern "C" fn ld32(bus: *mut Bus, addr: u32, _: u32, site: *const Site) -> u32 {
    at_site(unsafe { &mut *bus }, site, addr, |bus| {
        bus.read32(addr).rotate_right((addr & 3) * 8)
    })
}

extern "C" fn ld16(bus: *mut Bus, addr: u32, _: u32, site: *const Site) -> u32 {
    at_site(unsafe { &mut *bus }, site, addr, |bus| {
        (bus.read16(addr) as u32).rotate_right((addr & 1) * 8)
    })
}

extern "C" fn ld8(bus: *mut Bus, addr: u32, _: u32, site: *const Site) -> u32 {
    at_site(unsafe { &mut *bus }, site, addr, |bus| {
        bus.read8(addr) as u32
    })
}

extern "C" fn lds8(bus: *mut Bus, addr: u32, _: u32, site: *const Site) -> u32 {
    at_site(unsafe { &mut *bus }, site, addr, |bus| {
        bus.read8(addr) as i8 as u32
    })
}

extern "C" fn lds16(bus: *mut Bus, addr: u32, _: u32, site: *const Site) -> u32 {
    at_site(unsafe { &mut *bus }, site, addr, |bus| {
        if addr & 1 != 0 {
            bus.read8(addr) as i8 as u32
        } else {
            bus.read16(addr) as i16 as u32
        }
    })
}

extern "C" fn st32(bus: *mut Bus, addr: u32, v: u32, site: *const Site) {
    at_site(unsafe { &mut *bus }, site, addr, |bus| bus.write32(addr, v));
}

extern "C" fn st16(bus: *mut Bus, addr: u32, v: u32, site: *const Site) {
    at_site(unsafe { &mut *bus }, site, addr, |bus| {
        bus.write16(addr, v as u16)
    });
}

extern "C" fn st8(bus: *mut Bus, addr: u32, v: u32, site: *const Site) {
    at_site(unsafe { &mut *bus }, site, addr, |bus| {
        bus.write8(addr, v as u8)
    });
}

/// One instruction by the interpreter: `at` its address, with bit 0 set in Thumb state.
/// Gives 1 if it went somewhere else (the pipeline is refilled) and 2 if it called the BIOS
/// (which counts its own way back), when the block must end; else 0.
extern "C" fn interp(cpu: *mut Cpu, bus: *mut Bus, op: u32, at: u32) -> u32 {
    let (cpu, bus) = unsafe { (&mut *cpu, &mut *bus) };
    bus.tally[3] = bus.tally[3].wrapping_add(1);
    let thumb = at & 1 != 0;
    let pc = at & !1;
    let size = if thumb { 2 } else { 4 };
    cpu.next = pc.wrapping_add(size);
    cpu.r[15] = pc.wrapping_add(size * 2);
    cpu.flushed = false;
    let control = cpu.cpsr & 0xFF;
    bus.nonseq = false;
    bus.cut = false;
    bus.run = 1;
    let rest = bus.rest;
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
    if cpu.flushed {
        bus.cut = false;
        bus.nonseq = false;
        bus.run = 1;
    } else {
        bus.settle_fetch(cpu.next, thumb);
    }
    // It took what it took: the rest of the block may now run past something the game sees
    // to the clock, and the block ends here then (as after a call of the BIOS).
    let over = rest != NO_REST && {
        if bus.exact_stale {
            bus.set_exact();
        }
        bus.cycles + rest as u64 > bus.exact_at
    };
    bus.cycles -= pending;
    // A new mode, or interrupts let in: back to the dispatcher before going on to another
    // block.
    if cpu.cpsr & 0xFF != control {
        bus.stop = true;
    }
    bus.relink();
    if cpu.flushed {
        1
    } else {
        2 * (cpu.swi.is_some() || over) as u32
    }
}

/// A slow access in a block being made: its r15,
/// the clocks and `tight` counted up to it ([`NO_REST`]: it need not leave), its [`Site`]'s
/// `how`, and where its way out for a load that ran over is (a word; 0: none).
pub struct MadeSite {
    /// The two words that put its [`Site`]'s place in r2.
    ptr: usize,
    r15: u32,
    cycles: u32,
    how: u32,
    tight: u32,
    cold: usize,
}

/// The end of a load's instruction once more, for when it ran over: then out of the block.
struct Cold {
    site: usize,
    /// The register a load's value goes to.
    rd: u32,
    /// The clock the processor works inside for, when it is not counted already.
    counted: bool,
    after: u32,
    next: u32,
    cycles: u32,
}

/// How a slow access that takes longer than its block allowed for is dealt with.
#[derive(Clone, Copy, PartialEq)]
enum Over {
    /// The block ends with its instruction anyway.
    Ends,
    /// A store: the block is left after it by the bus's `stop`.
    Store,
    /// A load: its stub goes back to the way out put after the block.
    Load,
}

/// Turning one block of guest code into the reader's.
struct Block<'a> {
    a: Asm,
    bus: &'a Bus,
    thumb: bool,
    /// Clocks so far.
    cycles: u32,
    /// Fetches through the prefetch buffer since its head start was last used on them
    /// (see [`settle`](Self::settle)).
    fetches: u32,
    /// The most clocks more than `cycles` it may take: for what is only known as it runs.
    more: u32,
    /// The block has ended (a jump that is always taken).
    done: bool,
    /// How many instructions more the block may hold after this one.
    left: usize,
    /// The stubs' table (see [`Stubs`]).
    table: u32,
    /// Where it starts, and whether it is a wait (see [`Wait`]).
    start: u32,
    wait: bool,
    /// A short block (see `SHORT_MOST`).
    short: bool,
    /// Branches to put in once their target's block is made: where, and the target (with
    /// bit 0 set in Thumb state).
    links: Vec<(usize, u32)>,
    /// The slow accesses' return places.
    sites: Vec<MadeSite>,
    /// As `more`, with each access allowed what a quick one takes where a slow one that
    /// takes longer can leave the block after its instruction (see [`Site`]).
    tight: u32,
    /// The ways out after a load that ran over, put after the block's code.
    cold: Vec<Cold>,
    /// Where the rest of the block's clocks are told to the interpreter (the word to put
    /// them in), with the clocks and `tight` there.
    rests: Vec<(usize, u32, u32)>,
}

impl Block<'_> {
    /// The fetches since the last time take their clocks off the prefetch buffer's head
    /// start, each down to one clock while it lasts: as the interpreter does at each, done
    /// here for all of them before anything adds to the head start or reads it. Without
    /// flags (the game's are in the reader's): the least of two is taken with a shift.
    fn settle(&mut self) {
        let most = self.a.most;
        let fetches = std::mem::take(&mut self.fetches);
        let could = fetches * (self.bus.code_cost(self.start, self.thumb) - 1);
        if most == 0 || could == 0 {
            return;
        }
        let a = &mut self.a;
        // No more than eight halfwords ahead.
        a.put(0xE007_7FC7); // and r7, r7, r7, asr #31
        if could >= most {
            a.put(0xE287_E000 | most); // add lr, r7, #most: all of it
            a.put(0xE046_600E); // sub r6, r6, lr
            a.put(0xE3E0_7000 | (most - 1)); // mvn r7, #(most - 1): none left
        } else {
            a.put(0xE287_E000 | (most - could)); // add lr, r7, #(most - could)
            a.put(0xE00E_EFCE); // and lr, lr, lr, asr #31
            a.put(0xE28E_E000 | could); // add lr, lr, #could: the least of the two
            a.put(0xE046_600E); // sub r6, r6, lr
            a.put(0xE047_700E); // sub r7, r7, lr
        }
    }

    /// Clocks the processor works inside for: counted (as the instruction runs, when it
    /// has a condition), and the prefetch buffer reads on meanwhile.
    fn idle(&mut self, always: bool, n: u32) {
        if always {
            self.cycles += n;
        } else {
            self.a.put(0xE286_6000 | n); // add r6, r6, #n
        }
        if self.a.most != 0 {
            self.a.put(0xE287_7000 | n); // add r7, r7, #n
        }
    }

    /// The clocks to refill the pipeline at `target`, known now.
    fn refill(&self, target: u32) -> u32 {
        self.bus.refill_cost(target, self.thumb)
    }

    /// The bus carried data (when the instruction runs): the next fetch, at `next`, is
    /// not sequential.
    fn after_data(&mut self, next: u32) {
        // (Through the prefetch buffer it is sequential all the same, unless the cartridge
        // was read: see `at_site`.)
        let n = self.bus.nonseq_cost(next, self.thumb);
        // (Counted as the instruction runs: the block's bound allows for it.)
        self.tight += n;
        if n > 0 {
            self.a.put(0xE280_0000 | CHAIN << 16 | CHAIN << 12 | n); // add r6, r6, #n
        }
    }

    /// Leave for `target`, a place known now, having taken `cycles`. If the target is code
    /// that is made into blocks, the block goes on into its block (when made: the branch is
    /// put in then, see [`Jit::make`]) while the bus has no event due and nothing asked to
    /// stop; otherwise back to the dispatcher. A wait going round again always goes back.
    fn leave(&mut self, target: u32, cycles: u32, jump: bool) {
        self.settle();
        let credit = if jump { Credit::Zero } else { Credit::Keep };
        if target == self.start && self.wait {
            // The clocks of the blocks run before it, for the dispatcher (in the bus's
            // `pending`, which nothing else needs between blocks): none, and it knows
            // what one round took.
            self.a.exit_to(target, cycles | WAITED, credit);
            return;
        }
        if !compiles(target) {
            self.a.exit_to(target, cycles, credit);
            return;
        }
        let a = &mut self.a;
        // The game's flags are kept in r12 over the compares below: the block gone on
        // into takes them from there, and they are only stored on the way out.
        a.put(0xE10F_C000); // mrs r12, cpsr
        if cycles < 256 {
            a.put(0xE280_0000 | CHAIN << 16 | CHAIN << 12 | cycles); // add r6, r6, #cycles
        } else {
            a.mov_imm(0, cycles);
            a.put(0xE080_0000 | CHAIN << 16 | CHAIN << 12); // add r6, r6, r0
        }
        // One compare for an event due and a stop asked for: `link_at` is the clock
        // before either (see `Bus::relink`, which every slow way sets it by).
        a.put(0xE590_0000 | CTX << 16 | off_cycles()); // ldr r0, [bus, #cycles]
        a.put(0xE590_1000 | CTX << 16 | off_link_at()); // ldr r1, [bus, #link_at]
        a.put(0xE590_3000 | CTX << 16 | off_near_at()); // ldr r3, [bus, #near_at]
        a.put(0xE080_0000 | CHAIN); // add r0, r0, r6
        a.put(0xE040_3003); // sub r3, r0, r3
        a.put(0xE050_0001); // subs r0, r0, r1: past it, and out below
                            // Goes to the target's block once it is made: after a jump, with nothing in the
                            // prefetch buffer (the ways out below leave with none whatever r7 holds).
        let most = self.bus.buffer_most(target);
        if jump && most != 0 {
            a.put(0xE3E0_7000 | (most - 1)); // mvn r7, #(most - 1)
        }
        // Something the game sees to the clock may come before the target's block is
        // over: the dispatcher sees to it. (The most clocks that block takes are put in
        // with the branch to it, the two words before it: see `Jit::link`.)
        a.put(0xD373_0000); // cmnle r3, #bound
        let near = a.branch_hole(0xC); // bgt
        let site = a.branch_hole(AL);
        // (A short block runs on into short ones: up to the event, and no further.)
        self.links.push((
            site,
            target | self.thumb as u32 | if self.short { SHORT } else { 0 },
        ));
        let a = &mut self.a;
        a.land(near);
        a.land(site);
        a.put(0xE590_1000 | CTX << 16 | off_cpsr()); // ldr r1, [ctx, #cpsr]
        a.put(0xE20C_020F); // and r0, r12, #0xF0000000
        a.put(0xE3C1_120F); // bic r1, r1, #0xF0000000
        a.put(0xE181_1000); // orr r1, r1, r0
        a.put(0xE580_1000 | CTX << 16 | off_cpsr()); // str r1, [ctx, #cpsr]
        a.mov_imm(0, target);
        a.exit_with_r0(0, credit);
    }

    /// Done by the interpreter, ending the block if it jumps.
    fn interp(&mut self, op: u32, at: u32) {
        self.settle();
        // (Seventeen words from the slowest cartridge, at the most.)
        self.more += 160;
        self.a.store_flags();
        let most = self.a.most;
        if most != 0 {
            self.a.put(0xE287_E000 | most); // add lr, r7, #most
            self.a.put(0xE580_E000 | CTX << 16 | off_credit()); // str lr, [bus, #credit]
        }
        // The clocks counted so far, for the interpreter to run it at its time.
        self.a.mov_imm(12, self.cycles);
        self.a.put(0xE08C_C000 | CHAIN); // add r12, r12, r6
        self.a.put(0xE580_C000 | CTX << 16 | off_pending()); // str r12, [bus, #pending]
                                                             // The clocks the rest of the block may take after it (put in once the block is
                                                             // made): it may take long enough for that to matter.
        self.rests.push((self.a.here(), self.cycles, self.tight));
        self.a
            .put(0xE300_C000 | NO_REST >> 12 << 16 | NO_REST & 0xFFF); // movw r12, #rest
        self.a.put(0xE580_C000 | CTX << 16 | off_rest()); // str r12, [bus, #rest]
                                                          // It works on the processor's registers: the four kept here go there, and come back.
        self.a.put(STORE_KEPT);
        self.a.mov(0, CTX);
        self.a
            .put(0xE280_1000 | CTX << 16 | imm12(bus_at()).unwrap()); // add r1, ctx, #bus
        self.a.mov_imm(2, op);
        self.a.mov_imm(3, at | self.thumb as u32);
        self.a.call(interp as *const () as usize);
        self.a.put(LOAD_KEPT);
        self.a.put(0xE350_0000); // cmp r0, #0
        let stay = self.a.branch_hole(0x0); // beq
        self.a.put(0xE350_0001); // cmp r0, #1
        let jumped = self.a.branch_hole(0x0); // beq
        self.a.ret(self.cycles, Credit::Raw);
        self.a.land(jumped);
        self.a.ret(self.cycles | REFILL, Credit::Raw);
        self.a.land(stay);
        if most != 0 {
            self.a.put(0xE590_7000 | CTX << 16 | off_credit()); // ldr r7, [bus, #credit]
            self.a.put(0xE247_7000 | most); // sub r7, r7, #most
        }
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
                        b.a.load_reg(2, op & 15, pc);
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
                    b.leave(target, cycles, true);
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
        // Each register read where it is kept, or else brought into one for working.
        let hn = if matches!(code, 0xD | 0xF) {
            0
        } else {
            self.read(rn, 0, read_pc)
        };
        let mut host = op & 0xFFF0_0000 | hn << 16;
        if !imm {
            let hm = self.read(op & 15, 1, read_pc);
            if by_reg {
                let hs = self.read((op >> 8) & 15, 2, read_pc);
                host |= (op & 0xF0) | hs << 8 | hm;
                // The shift's clock, when it runs.
                if cond == AL {
                    self.cycles += 1;
                } else {
                    self.tight += 1;
                    self.a.put(cond << 28 | 0x0286_6001); // add r6, r6, #1
                }
                if self.a.most != 0 {
                    self.a.put(cond << 28 | 0x0287_7001); // add r7, r7, #1
                }
            } else {
                host |= (op & 0xFF0) | hm;
            }
        } else {
            host |= op & 0xFFF;
        }
        let compare = (8..=11).contains(&code);
        // The result straight into the register kept for it, or r3 and stored from there.
        let hd = kept(rd).unwrap_or(3);
        if !compare {
            host |= hd << 12;
        }
        if s && !compare && cond != AL {
            // It sets the flags its own condition is of: the result is stored by the flags
            // as they were before it (ADCEQS leaving a number that is not zero still wrote
            // it), so the two are jumped over together rather than each asked the condition.
            let skip = self.a.branch_hole(cond ^ 1);
            self.a.put(host & 0x0FFF_FFFF | AL << 28);
            if hd == 3 {
                self.a.store_reg(AL, 3, rd);
            }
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
        } else if hd == 3 {
            self.a.store_reg(cond, 3, rd);
        }
    }

    /// The reader's register the game's `guest` is read from: the one it is kept in, or
    /// `temp` with it brought there (r15 reads as `pc`).
    fn read(&mut self, guest: u32, temp: u32, pc: u32) -> u32 {
        kept(guest).unwrap_or_else(|| {
            self.a.load_reg(temp, guest, pc);
            temp
        })
    }

    fn mul(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let rd = (op >> 16) & 15;
        let (rn, rs, rm) = ((op >> 12) & 15, (op >> 8) & 15, op & 15);
        if rd == 15 {
            return self.interp(fallback.0, fallback.1);
        }
        let cond = op >> 28;
        let skip = (cond != AL).then(|| self.a.branch_hole(cond ^ 1));
        if op & (1 << 20) != 0 && self.carry_read(self.next_of(pc)) {
            self.a.load_reg(0, rm, pc);
            self.a.load_reg(1, rs, pc);
            if op & (1 << 21) != 0 {
                self.a.load_reg(2, rn, pc);
            } else {
                self.a.mov_imm(2, 0);
            }
            self.mul_carry(carry_short as *const () as usize);
        }
        self.a.load_reg(0, rn, pc);
        self.a.load_reg(2, rs, pc);
        self.a.load_reg(1, rm, pc);
        self.mul_clocks(true, (op >> 21) & 1, cond == AL);
        self.a
            .put((op & 0x0FF0_00F0) | AL << 28 | 3 << 16 | 2 << 8 | 1);
        self.a.store_reg(AL, 3, rd);
        // (After the multiplier, the next fetch is not sequential.)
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
        if op & (1 << 20) != 0 && self.carry_read(self.next_of(pc)) {
            self.a.load_reg(0, rm, 0);
            self.a.load_reg(1, rs, 0);
            if op & (1 << 21) != 0 {
                self.a.load_reg(2, lo, 0);
                self.a.load_reg(3, hi, 0);
            } else {
                self.a.mov_imm(2, 0);
                self.a.mov_imm(3, 0);
            }
            let signed = op & (1 << 22) != 0;
            self.mul_carry(if signed {
                carry_signed as *const () as usize
            } else {
                carry_unsigned as *const () as usize
            });
        }
        self.a.load_reg(3, hi, 0);
        self.a.load_reg(2, rs, 0);
        self.a.load_reg(1, rm, 0);
        self.mul_clocks(op & (1 << 22) != 0, 1 + ((op >> 21) & 1), cond == AL);
        // (The low half in lr: nothing is called before it is stored.)
        self.a.load_reg(14, lo, 0);
        self.a
            .put((op & 0x0FF0_00F0) | AL << 28 | 3 << 16 | 14 << 12 | 2 << 8 | 1);
        self.a.store_reg(AL, 14, lo);
        self.a.store_reg(AL, 3, hi);
        self.after_data(self.next_of(pc));
        if let Some(s) = skip {
            self.a.land(s);
        }
    }

    /// The carry flag a multiply leaves (see `cpu::mul_carry`), worked out by `f` from r0 to
    /// r3 and put in the reader's flags ahead of the multiply, which keeps it.
    fn mul_carry(&mut self, f: usize) {
        // (r4 keeps the flags over the call; what it keeps of the game's waits on the stack.)
        self.a.put(0xE92D_4010); // push {r4, lr}
        self.a.put(0xE10F_4000); // mrs r4, cpsr
        self.a.call(f);
        self.a.put(0xE3C4_4202); // bic r4, r4, #0x20000000
        self.a.put(0xE184_4E80); // orr r4, r4, r0, lsl #29
        self.a.put(0xE128_F004); // msr cpsr_f, r4
        self.a.put(0xE8BD_4010); // pop {r4, lr}
    }

    /// Whether the carry flag a multiply leaves may be read: by an instruction of this
    /// block from `at` on before another sets the flag, or after the block. It nearly never
    /// is (the flag means nothing), and is not worked out then.
    fn carry_read(&self, mut at: u32) -> bool {
        for _ in 0..self.left {
            let op = if self.thumb {
                match thumb_as_arm(
                    self.bus.peek16(at),
                    self.bus.peek16(at.wrapping_add(2)),
                    at,
                    self.bus,
                ) {
                    Thumb::Arm(op, _) => op,
                    Thumb::Const(..) => {
                        at = at.wrapping_add(2);
                        continue;
                    }
                    _ => return true,
                }
            } else {
                self.bus.peek32(at)
            };
            match carry_use(op) {
                Some(true) => return true,
                Some(false) => return false,
                None => at = at.wrapping_add(if self.thumb { 2 } else { 4 }),
            }
        }
        true
    }

    /// The clocks a multiply by r2 takes, and `more` (an accumulate's, a long one's): the
    /// prefetch buffer reads on through them.
    /// `always`: the instruction has no condition, and the most it can take is counted
    /// with the block's clocks; otherwise all of it is counted as it runs, and the block's
    /// bound allows for it.
    fn mul_clocks(&mut self, signed: bool, more: u32, always: bool) {
        self.more += 4 + more;
        if always {
            self.cycles += 4 + more;
        } else {
            self.tight += 4 + more;
        }
        self.a.mul_clocks(signed, always);
        if self.a.most != 0 {
            self.a.put(0xE287_7004 + more); // add r7, r7, #(4 + more)
            self.a.put(0xE047_700C); // sub r7, r7, r12
        }
        if more != 0 && !always {
            self.a.put(0xE280_0000 | CHAIN << 16 | CHAIN << 12 | more); // add r6, r6, #more
        }
    }

    /// A load or store of a word or byte.
    fn single(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let (pre, up, byte, wb, load) = (
            op & (1 << 24) != 0,
            op & (1 << 23) != 0,
            op & (1 << 22) != 0,
            op & (1 << 21) != 0,
            op & (1 << 20) != 0,
        );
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
        self.access(
            op >> 28,
            Access {
                pre,
                up,
                wb: wb || !pre,
                load,
                rn,
                rd,
                offset,
                f,
            },
            pc,
        );
    }

    fn halfword(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let (pre, up, wb, load) = (
            op & (1 << 24) != 0,
            op & (1 << 23) != 0,
            op & (1 << 21) != 0,
            op & (1 << 20) != 0,
        );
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
        self.access(
            op >> 28,
            Access {
                pre,
                up,
                wb: wb || !pre,
                load,
                rn,
                rd,
                offset,
                f,
            },
            pc,
        );
    }

    /// Call the stub for a `kind` of access at the address in r0 (see [`Stubs`]).
    fn stub(&mut self, kind: usize, pc: u32, how: u32, over: Over) -> usize {
        // Where its `Site` is, for the slow way (put in when the block has its place).
        let ptr = self.a.here();
        self.a.put(0xE300_2000); // movw r2, #0
        self.a.put(0xE340_2000); // movt r2, #0
        self.a.put(0xE1A0_3C20); // mov r3, r0, lsr #24
        self.a.mov_imm(12, self.table + kind as u32 * 1024);
        self.a.put(0xE79C_C103); // ldr r12, [r12, r3, lsl #2]
        self.a.put(0xE12F_FF3C); // blx r12
                                 // A word from the slowest cartridge, and the fetch after it.
        self.more += 24;
        // Or a word of the work memories (the slowest a quick access is), the clock the
        // processor works inside for after a load, and the fetch after it.
        let quick = self.bus.read_cost32(0x0200_0000).max(6)
            + 1
            + self.bus.nonseq_cost(self.next_of(pc), self.thumb);
        self.tight += quick.min(24);
        let tight = if over == Over::Ends {
            NO_REST
        } else {
            self.tight
        };
        // Where it comes back to: a slow access looks itself up by it.
        self.sites.push(MadeSite {
            ptr,
            r15: pc,
            cycles: self.cycles,
            how,
            tight,
            cold: 0,
        });
        self.sites.len() - 1
    }

    /// The end of a load's instruction for when it ran over (see [`Cold`]).
    fn cold(&mut self, c: &Cold) {
        if !c.counted {
            self.a.put(0xE286_6001); // add r6, r6, #1
        }
        if self.a.most != 0 {
            self.a.put(0xE287_7001); // add r7, r7, #1
        }
        if c.rd != 15 {
            self.a.store_reg(AL, 0, c.rd);
        }
        if c.after > 0 {
            self.a
                .put(0xE280_0000 | CHAIN << 16 | CHAIN << 12 | c.after); // add r6, r6, #after
        }
        self.a.exit_to(c.next, c.cycles, Credit::Keep);
    }

    /// A block transfer (LDM, STM; Thumb's PUSH and POP), when it is a plain one.
    fn multiple(&mut self, op: u32, pc: u32, fallback: (u32, u32)) {
        let cond = op >> 28;
        let (pre, up, user, wb, load) = (
            op & (1 << 24) != 0,
            op & (1 << 23) != 0,
            op & (1 << 22) != 0,
            op & (1 << 21) != 0,
            op & (1 << 20) != 0,
        );
        let rn = (op >> 16) & 15;
        let list = op & 0xFFFF;
        if user
            || list == 0
            || rn == 15
            || list & (1 << rn) != 0
            || (!load && list & (1 << 15) != 0)
        {
            return self.interp(fallback.0, fallback.1);
        }
        let n = list.count_ones();
        let skip = (cond != AL).then(|| self.a.branch_hole(cond ^ 1));
        let a = &mut self.a;
        // Where the first word is from the base register, and then from it as it stands
        // while the words go (written back already; it is not one of them).
        let first = match (up, pre) {
            (true, true) => 4,
            (true, false) => 0,
            (false, true) => -(n as i32 * 4),
            (false, false) => 4 - n as i32 * 4,
        };
        let moved = match (wb, up) {
            (false, _) => 0,
            (true, true) => n as i32 * 4,
            (true, false) => -(n as i32 * 4),
        };
        if wb {
            a.load_reg(0, rn, pc);
            let move_by = if up { 0xE280_0000 } else { 0xE240_0000 }; // add/sub r0, r0, #4n
            a.put(move_by | imm12(n * 4).unwrap());
            a.store_reg(AL, 0, rn);
        }
        let to_pc = load && list & (1 << 15) != 0;
        let mut last_site = None;
        let mut word = 0i32;
        for i in 0..16 {
            if list & (1 << i) == 0 {
                continue;
            }
            let last = list >> i == 1;
            let how = match (last, to_pc) {
                (false, _) => 0,
                (true, true) => LAST,
                (true, false) => LAST | SEQ | (load as u32) << 8,
            };
            // The word's address, made a word's.
            self.a.load_reg(0, rn, pc);
            let by = first + word * 4 - moved;
            word += 1;
            match by {
                0 => {}
                1.. => self.a.put(0xE280_0000 | imm12(by as u32).unwrap()), // add r0, r0, #by
                _ => self.a.put(0xE240_0000 | imm12(-by as u32).unwrap()),  // sub r0, r0, #-by
            }
            self.a.put(0xE3C0_0003); // bic r0, r0, #3
            if load {
                let site = self.stub(LD32, pc, how, if to_pc { Over::Ends } else { Over::Load });
                if i != 15 {
                    self.a.store_reg(AL, 0, i);
                }
                if last && !to_pc {
                    last_site = Some((site, i));
                }
            } else {
                self.a.load_reg(1, i, pc);
                self.stub(ST32, pc, how, Over::Store);
            }
        }
        if to_pc {
            let (thumb, cycles) = (self.thumb, self.cycles + 1);
            self.a.exit_dynamic(0, thumb, cycles);
            if cond == AL {
                self.done = true;
            }
        } else {
            if load {
                self.idle(cond == AL, 1);
            }
            let next = self.next_of(pc);
            self.after_data(next);
            if !load {
                self.stop_after_store(pc);
            }
            if let Some((site, rd)) = last_site {
                let after = self.bus.nonseq_cost(next, self.thumb);
                self.cold.push(Cold {
                    site,
                    rd,
                    counted: cond == AL,
                    after,
                    next,
                    cycles: self.cycles,
                });
            }
        }
        if let Some(s) = skip {
            self.a.land(s);
        }
    }

    fn access(&mut self, cond: u32, m: Access, pc: u32) {
        let skip = (cond != AL).then(|| self.a.branch_hole(cond ^ 1));
        let base = self.read(m.rn, 0, pc);
        // The address moved by the offset: into r0 when that is all it is for, else into
        // r12 (it is written back, or the access is at the address before it moved).
        let to = if m.pre && !m.wb { 0 } else { 12 };
        let (add, sub) = (0xE080_0000u32, 0xE040_0000u32);
        let op = if m.up { add } else { sub } | base << 16 | to << 12;
        match m.offset {
            Offset::Imm(n) => match imm12(n) {
                Some(imm) => self.a.put(op | 1 << 25 | imm),
                None => {
                    self.a.mov_imm(1, n);
                    self.a.put(op | 1);
                }
            },
            Offset::Shifted(rm, shift) => {
                let rm = self.read(rm, 1, pc);
                self.a.put(op | shift | rm);
            }
        }
        // To the stub for this kind of access and this region (see [`Stubs`]): the address
        // in r0, a value stored in r1 (r15 stored is one instruction further on).
        if !m.load {
            self.a.load_reg(1, m.rd, pc.wrapping_add(4));
        }
        if m.pre && to != 0 {
            self.a.mov(0, 12);
        } else if !m.pre && base != 0 {
            self.a.mov(0, base);
        }
        // The base register is written back before the access: what is loaded into it
        // comes after, and nothing in between reads it.
        if m.wb {
            self.a.store_reg(AL, 12, m.rn);
        }
        let how = match (m.load, m.rd == 15) {
            (true, true) => LAST,
            (load, _) => LAST | SEQ | (load as u32) << 8,
        };
        let over = match (m.load, m.rd == 15) {
            (true, true) => Over::Ends,
            (true, false) => Over::Load,
            (false, _) => Over::Store,
        };
        let site = self.stub(m.f, pc, how, over);
        if m.load {
            if m.rd == 15 {
                let thumb = self.thumb;
                // A load to r15 always goes, whatever the condition: it was checked above.
                let cycles = self.cycles + 1;
                self.a.exit_dynamic(0, thumb, cycles);
                if cond == AL {
                    self.done = true;
                }
            } else {
                self.idle(cond == AL, 1);
                self.a.store_reg(AL, 0, m.rd);
                let next = self.next_of(pc);
                self.after_data(next);
                let after = self.bus.nonseq_cost(next, self.thumb);
                self.cold.push(Cold {
                    site,
                    rd: m.rd,
                    counted: cond == AL,
                    after,
                    next,
                    cycles: self.cycles,
                });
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
        // What the store makes the next fetch cost, counted already (see `after_data`):
        // not on this way out, where what was started (a DMA, which takes the bus after
        // that fetch has begun) may come first.
        let late = self.bus.nonseq_cost(next, self.thumb);
        let a = &mut self.a;
        a.put(0xE5D0_C000 | CTX << 16 | off_stop()); // ldrb r12, [bus, #stop]
        a.put(0xE08F_F10C); // add pc, pc, r12, lsl #2: on to the jump, or past it
        a.put(0xE1A0_0000); // nop (not run)
        let go_on = a.branch_hole(AL);
        if late > 0 {
            a.put(0xE240_0000 | CHAIN << 16 | CHAIN << 12 | late); // sub r6, r6, #late
            a.exit_to(next, cycles | LATE, Credit::Keep);
        } else {
            a.exit_to(next, cycles, Credit::Keep);
        }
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
                match kept(rd) {
                    Some(k) => self.a.mov_imm(k, v),
                    None => {
                        self.a.mov_imm(0, v);
                        self.a.store_reg(AL, 0, rd);
                    }
                }
                // A constant read from the cartridge: the bus carried data.
                let most = self.a.most;
                if cycles > 0 && most != 0 {
                    // The prefetch buffer stops for it (a clock more if it was a clock
                    // from the end of a halfword) and begins again with nothing; the next
                    // fetch is a nonsequential one.
                    let s = self.bus.code_cost(at, true);
                    if s == 2 {
                        self.a.put(0xE207_E001); // and lr, r7, #1
                    } else {
                        self.a.mov_imm(12, LAST_CLOCK[s as usize].as_ptr() as u32);
                        self.a.put(0xE287_E000 | most); // add lr, r7, #most
                        self.a.put(0xE7DC_E00E); // ldrb lr, [r12, lr]
                    }
                    self.tight += 1;
                    self.a.put(0xE086_600E); // add r6, r6, lr
                    self.a.put(0xE3E0_7000 | (most - 1)); // mvn r7, #(most - 1)
                    self.cycles += self.bus.nonseq_more(at, true);
                } else if cycles > 0 {
                    self.after_data(at.wrapping_add(2));
                }
            }
            Thumb::Branch(cond, target) => self.cond_exit(cond, |b| {
                let cycles = b.cycles + b.refill(target);
                b.leave(target, cycles, true);
            }),
            Thumb::Call(target, ret) => {
                self.a.mov_imm(0, ret);
                self.a.store_reg(AL, 0, 14);
                self.cycles += self.bus.code_cost(at, true);
                let cycles = self.cycles + self.refill(target);
                self.leave(target, cycles, true);
                self.done = true;
                return 2;
            }
            Thumb::Bx(rm) => {
                self.a.load_reg(2, rm, pc);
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
const STUB_ROOM: usize = 16384;

/// The code a block calls for a memory access, by the kind of access and the address's top
/// byte: the address in r0, a value to store in r1, a value loaded back in r0; the reader's
/// flags kept. The work memories are read and written there and then, their clocks counted
/// in r6 (a write to a page code was made from goes the slow way); everything else goes to
/// the bus (the slow way), its flags kept across the call.
struct Stubs {
    /// Where the stubs are for, by kind then top byte: the table blocks read.
    table: Box<[u32; KINDS * 256]>,
    /// The memories they were made for: the work memories and the code-page marks.
    made_for: Option<(usize, usize, usize, usize)>,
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
                0xE1A0_C000 | CHAIN,                     // mov r12, r6
                0xE580_C000 | CTX << 16 | off_pending(), // str r12, [bus, #pending]
                // The prefetch buffer's head start, which the access changes.
                0xE580_7000 | CTX << 16 | off_credit_x(), // str r7, [bus, #credit_x]
                0xE1A0_3002,                              // mov r3, r2: its `Site`
                0xE1A0_2001,                              // mov r2, r1
                0xE1A0_1000,                              // mov r1, r0
                0xE280_0000 | CTX << 16 | imm12(bus_at()).unwrap(), // add r0, ctx, #bus
                0xE59F_C020,                              // ldr r12, [pc, #32]
                0xE12F_FF3C,                              // blx r12
                0xE590_7000 | CTX << 16 | off_credit_x(), // ldr r7, [bus, #credit_x]
                // A load that ran over goes back to its way out of the block instead.
                0xE590_C000 | CTX << 16 | off_alt(), // ldr r12, [bus, #alt]
                0xE35C_0000,                         // cmp r12, #0
                0x158D_C004,                         // strne r12, [sp, #4]
                0x13A0_C000,                         // movne r12, #0
                0x1580_C000 | CTX << 16 | off_alt(), // strne r12, [bus, #alt]
                0xE128_F004,                         // msr cpsr_f, r4
                0xE8BD_8010,                         // pop {r4, pc}
                helper(k) as u32,
            ]);
        }
        // The quick ways, for each work memory: (shift keeping the offset, base, first page,
        // clocks of a halfword, clocks of a word).
        let mems = [
            (
                14,
                ewram,
                0,
                bus.read_cost16(0x0200_0000),
                bus.read_cost32(0x0200_0000),
            ),
            (
                17,
                iwram,
                1024,
                bus.read_cost16(0x0300_0000),
                bus.read_cost32(0x0300_0000),
            ),
        ];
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
                // The offset in the memory, made aligned (for a word, which word): in r2
                // for a load, in r3 for a store (whose slow way wants r2 as it came).
                let word = k == LD32 || k == ST32;
                let o = if matches!(k, ST32 | ST16 | ST8) { 3 } else { 2 };
                if word || align == 0 {
                    w.push(0xE1A0_0000 | o << 12 | sh << 7); // mov o, r0, lsl #sh
                    w.push(0xE1A0_0020 | o << 12 | o | (sh + 2 * word as u32) << 7);
                // mov o, o, lsr #sh (+ 2)
                } else {
                    w.push(0xE3C0_0000 | o << 12 | align); // bic o, r0, #align
                    w.push(0xE1A0_0000 | o << 12 | o | sh << 7); // mov o, o, lsl #sh
                    w.push(0xE1A0_0020 | o << 12 | o | sh << 7); // mov o, o, lsr #sh
                }
                let lit_at = |w: &Vec<u32>, lit: usize| (lit - (w.len() + 2)) as u32 * 4;
                match k {
                    LD32 | LD16 | LD8 | LDS8 => {
                        // ldr r12, [pc, #base]: the literal after this stub's words.
                        let n = match k {
                            LD8 | LDS8 => 5,
                            LD32 => 7,
                            _ => 8,
                        };
                        let lit = w.len() + n;
                        w.push(0xE59F_C000 | lit_at(&w, lit));
                        match k {
                            LD32 => {
                                w.push(0xE79C_1102); // ldr r1, [r12, r2, lsl #2]
                                                     // Turned by the address's bottom two bits, in bytes (a
                                                     // turn by a register goes by its bottom five bits).
                                w.push(0xE1A0_3180); // mov r3, r0, lsl #3
                                w.push(0xE1A0_0371); // mov r0, r1, ror r3
                            }
                            LD16 => {
                                w.push(0xE19C_10B2); // ldrh r1, [r12, r2]
                                w.push(0xE200_3000 | align); // and r3, r0, #align
                                w.push(0xE1A0_3183); // mov r3, r3, lsl #3
                                w.push(0xE1A0_0371); // mov r0, r1, ror r3
                            }
                            LD8 => w.push(0xE7DC_0002), // ldrb r0, [r12, r2]
                            _ => w.push(0xE19C_00D2),   // ldrsb r0, [r12, r2]
                        }
                        w.push(0xE286_6000 | clocks); // add r6, r6, #clocks
                        w.push(0xE287_7000 | clocks); // add r7, r7, #clocks: the buffer reads on
                        w.push(0xE12F_FF1E); // bx lr
                        debug_assert_eq!(w.len(), lit);
                        w.push(base);
                    }
                    _ => {
                        // A write: first whether code was made from its page (the mark is
                        // nothing or one): on to the store, or back a word to the slow way.
                        let lit = w.len() + 9;
                        w.push(0xE59F_C000 | lit_at(&w, lit)); // ldr r12, [pc, #pages]
                                                               // ldrb r12, [r12, r3, lsr #8] (a word's number: lsr #6)
                        w.push(if word { 0xE7DC_C323 } else { 0xE7DC_C423 });
                        w.push(0xE04F_F10C); // sub pc, pc, r12, lsl #2
                        let to_slow = w.len();
                        w.push(0); // b slow
                        w.push(0xE59F_C000 | lit_at(&w, lit + 1)); // ldr r12, [pc, #base]
                        w.push(match k {
                            ST32 => 0xE78C_1103, // str r1, [r12, r3, lsl #2]
                            ST16 => 0xE18C_10B3, // strh r1, [r12, r3]
                            _ => 0xE7CC_1003,    // strb r1, [r12, r3]
                        });
                        w.push(0xE286_6000 | clocks); // add r6, r6, #clocks
                        w.push(0xE287_7000 | clocks); // add r7, r7, #clocks: the buffer reads on
                        w.push(0xE12F_FF1E); // bx lr
                        debug_assert_eq!(w.len(), lit);
                        w.push(pages + first);
                        w.push(base);
                        w[to_slow] = branch(to_slow * 4, slow[k]);
                    }
                }
            }
        }
        // The cartridge read as data, its quick ways, for each of its regions (but the last,
        // where an EEPROM may be) and each kind of load. They do what the slow way does
        // (see `at_site` and `Bus::data`) where that is plain: a read inside the cartridge
        // (not its first 256 bytes, where the clock may answer), with no DMA waiting, not
        // following a word read before it, with what the block's bound allows for still
        // ahead of it; and the site's own rules the plain ones (`Site::last_clock`). Else,
        // the slow way. The site's numbers are read from its `Site` (r2).
        let mut rom_quick = [[0usize; 5]; KINDS];
        let rom_len = (bus.rom.len() as u32).saturating_sub(4);
        let rom_base = bus.rom.as_ptr() as u32;
        for (k, row) in rom_quick.iter_mut().enumerate() {
            if !matches!(k, LD32 | LD16 | LD8 | LDS8) || bus.rom.len() < 0x200 {
                row.fill(slow[k]);
                continue;
            }
            for (i, q) in row.iter_mut().enumerate() {
                *q = w.len() * 4;
                let region = 0x0800_0000 + ((i as u32) << 24);
                let clocks = bus.data_cost(region, k == LD32);
                // Branches to the way out to the slow one, put in at the end.
                let mut to_slow = Vec::new();
                let mut hole = |w: &mut Vec<u32>, cond: u32| {
                    to_slow.push(w.len());
                    w.push(cond << 28 | 0x0A00_0000);
                };
                let lit_len = w.len(); // (patched below)
                w.extend([
                    0xE92D_4010, // push {r4, lr}
                    0xE10F_4000, // mrs r4, cpsr: the flags, kept
                    0xE3C0_C4FE, // bic r12, r0, #0xFE000000: where in the cartridge
                    0,           // ldr r1, [pc, #len]
                    0xE15C_0001, // cmp r12, r1
                ]);
                hole(&mut w, 0x8); // bhi: past its end
                w.push(0xE35C_0C01); // cmp r12, #0x100
                hole(&mut w, 0x3); // blo: where the clock may answer
                if bus.fast {
                    // Fast mode: the read's clocks and the fetch after, the same each time.
                    w.extend([
                        0xE592_3000 | off_site!(more), // ldr r3, [r2, #more]
                        0xE283_E000 | clocks,          // add lr, r3, #clocks
                    ]);
                } else {
                    w.extend([
                        0xE592_1000 | off_site!(last_clock), // ldr r1, [r2, #last_clock]
                        0xE351_0000,                         // cmp r1, #0
                    ]);
                    hole(&mut w, 0x0); // beq: not the plain rules
                    w.extend([
                        0xE5DA_3000 | off_bus!(exact_stale), // ldrb r3, [bus, #exact_stale]
                        0xE5DA_E000 | off_bus!(over),        // ldrb lr, [bus, #over]
                        0xE193_300E,                         // orrs r3, r3, lr
                    ]);
                    hole(&mut w, 0x1); // bne
                    w.extend([
                        0xE59A_3000 | (off_bus!(dma_at) + 4), // ldr r3, [bus, #dma_at + 4]
                        0xE373_0001,                          // cmn r3, #1: none waiting
                    ]);
                    hole(&mut w, 0x1); // bne
                    w.extend([
                        0xE59A_3000 | off_bus!(run), // ldr r3, [bus, #run]
                        0xE153_0000,                 // cmp r3, r0: a word after the last
                    ]);
                    hole(&mut w, 0x0); // beq
                    w.extend([
                        // Reading the cartridge stops the prefetch buffer: a clock more if it
                        // is stopped a clock before the end of a halfword.
                        0xE592_3000 | off_site!(most), // ldr r3, [r2, #most]
                        0xE097_E003,                   // adds lr, r7, r3: how far ahead it is
                        0x43A0_E000,                   // movmi lr, #0
                        0xE35E_0048,                   // cmp lr, #72
                        0xC3A0_E048,                   // movgt lr, #72
                        0xE7D1_E00E,                   // ldrb lr, [r1, lr]
                        0xE28E_E000 | clocks,          // add lr, lr, #clocks: the read
                        0xE592_3000 | off_site!(more), // ldr r3, [r2, #more]
                        0xE08E_E003,                   // add lr, lr, r3: the fetch after
                        // Past what the block's bound allows for: the slow way sees to it.
                        0xE592_3000 | off_site!(rest), // ldr r3, [r2, #rest]
                        0xE300_1000 | (NO_REST >> 12) << 16 | (NO_REST & 0xFFF), // movw r1, #NO_REST
                        0xE153_0001,                                             // cmp r3, r1
                    ]);
                    let no_check = w.len();
                    w.push(0x0A00_0000); // beq on
                    w.extend([
                        0xE592_1000 | off_site!(cycles), // ldr r1, [r2, #cycles]
                        0xE083_3001,                     // add r3, r3, r1
                        0xE083_3006,                     // add r3, r3, r6
                        0xE083_300E,                     // add r3, r3, lr
                        0xE59A_1000 | off_cycles(),      // ldr r1, [bus, #cycles]
                        0xE083_3001,                     // add r3, r3, r1
                        0xE59A_1000 | off_near_at(),     // ldr r1, [bus, #near_at]
                        0xE053_3001,                     // subs r3, r3, r1
                    ]);
                    hole(&mut w, 0xC); // bgt
                    let on = w.len();
                    w[no_check] |= (on - no_check - 2) as u32;
                }
                w.extend([
                    0xE086_600E,                            // add r6, r6, lr: its clocks
                    0xE592_7000 | off_site!(r7_after),      // ldr r7, [r2, #r7_after]
                    0xE3A0_3000,                            // mov r3, #0
                    0xE5CA_3000 | off_bus!(cut),            // strb r3, [bus, #cut]
                    0xE3A0_3001,                            // mov r3, #1
                    0xE5CA_3000 | off_bus!(nonseq),         // strb r3, [bus, #nonseq]
                    0xE58A_3000 | off_bus!(run),            // str r3, [bus, #run]
                    0xE592_3000 | off_site!(r15),           // ldr r3, [r2, #r15]
                    0xE58A_3000 | off_bus!(prefetch),       // str r3, [bus, #prefetch]
                    0xE5D2_3000 | off_site!(thumb),         // ldrb r3, [r2, #thumb]
                    0xE5CA_3000 | off_bus!(prefetch_thumb), // strb r3, [bus, #prefetch_thumb]
                ]);
                let lit_rom = w.len();
                w.push(0); // ldr r1, [pc, #rom]
                match k {
                    LD32 => w.extend([
                        0xE3CC_C003, // bic r12, r12, #3
                        0xE791_100C, // ldr r1, [r1, r12]
                        0xE1A0_3180, // mov r3, r0, lsl #3
                        0xE1A0_0371, // mov r0, r1, ror r3
                    ]),
                    LD16 => w.extend([
                        0xE3CC_C001, // bic r12, r12, #1
                        0xE191_10BC, // ldrh r1, [r1, r12]
                        0xE200_3001, // and r3, r0, #1
                        0xE1A0_3183, // mov r3, r3, lsl #3
                        0xE1A0_0371, // mov r0, r1, ror r3
                    ]),
                    LD8 => w.push(0xE7D1_000C), // ldrb r0, [r1, r12]
                    _ => w.push(0xE191_00DC),   // ldrsb r0, [r1, r12]
                }
                w.extend([
                    0xE128_F004, // msr cpsr_f, r4
                    0xE8BD_8010, // pop {r4, pc}
                ]);
                let out = w.len();
                w.extend([
                    0xE128_F004, // msr cpsr_f, r4
                    0xE8BD_4010, // pop {r4, lr}
                ]);
                let b = w.len();
                w.push(branch(b * 4, slow[k]));
                let len_at = w.len();
                w.push(rom_len);
                let base_at = w.len();
                w.push(rom_base);
                let lit = |from: usize, to: usize| ((to - (from + 2)) as u32) * 4;
                w[lit_len + 3] = 0xE59F_1000 | lit(lit_len + 3, len_at);
                w[lit_rom] = 0xE59F_1000 | lit(lit_rom, base_at);
                for h in to_slow {
                    w[h] |= ((out - h - 2) as u32) & 0x00FF_FFFF;
                }
            }
        }
        assert!(w.len() * 4 <= STUB_ROOM);
        // (The stubs and the blocks reach these by an offset of twelve bits.)
        assert!(off_alt() < 4096 && off_rest() < 4096);
        exec.write(0, &w);
        let start = exec.at(0) as u32;
        for k in 0..KINDS {
            for top in 0..256 {
                let at = match top {
                    2 => quick[0][k],
                    3 => quick[1][k],
                    8..=0xC => rom_quick[k][top - 8],
                    _ => slow[k],
                };
                self.table[k * 256 + top] = start + at as u32;
            }
        }
        self.made_for = Some((
            ewram as usize,
            iwram as usize,
            pages as usize,
            bus.rom.as_ptr() as usize,
        ));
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
            let base = if op & (1 << 11) != 0 {
                0xE1D0_00B0
            } else {
                0xE1C0_00B0
            };
            arm(base | r3 << 16 | r0 << 12 | (off >> 4) << 8 | (off & 15))
        }
        18 | 19 => {
            let base = if op & (1 << 11) != 0 {
                0xE59D_0000
            } else {
                0xE58D_0000
            };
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
            let base = if op & 0x80 != 0 {
                0xE24D_DF00
            } else {
                0xE28D_DF00
            };
            arm(base | (op & 0x7F))
        }
        26 | 27 => match (op >> 8) & 15 {
            14 | 15 => Thumb::Interp,
            cond => Thumb::Branch(cond, pc.wrapping_add(((op & 0xFF) as i8 as i32 * 2) as u32)),
        },
        28 => Thumb::Branch(
            AL,
            pc.wrapping_add((((op & 0x7FF) << 21) as i32 >> 20) as u32),
        ),
        30 if next >> 11 == 31 => {
            let lr = pc.wrapping_add((((op & 0x7FF) << 21) as i32 >> 9) as u32);
            Thumb::Call(
                lr.wrapping_add(((next & 0x7FF) as u32) << 1),
                at.wrapping_add(4) | 1,
            )
        }
        30 => Thumb::Const(
            14,
            pc.wrapping_add((((op & 0x7FF) << 21) as i32 >> 9) as u32),
            0,
        ),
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
                    self.flags = if matches!(code, 2..=4 | 10 | 11) {
                        2
                    } else {
                        1
                    };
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
    /// The most clocks it can take, with [`WAIT`] if it is a wait.
    bound: u32,
    links: Vec<(usize, u32)>,
    sites: Vec<MadeSite>,
}

/// Set in a block's bound: it is a wait, going round until an event changes what it reads.
const WAIT: u32 = 1 << 31;

/// Whether an ARM instruction only works on registers and goes on to the next: no clock
/// but its fetch's, and no way out of the block.
fn plain(op: u32) -> bool {
    if op >> 28 == 0xF {
        return true;
    }
    let imm = op & (1 << 25) != 0;
    let code = (op >> 21) & 15;
    let compare = (8..=11).contains(&code);
    if (op >> 25) & 7 > 1 || (!imm && op & 0x10 != 0) || (compare && op & (1 << 20) == 0) {
        return false;
    }
    compare || (op >> 12) & 15 != 15
}

/// What an instruction does with the carry flag it finds: reads it or may leave the block
/// with it (`Some(true)`), sets it whatever it was (`Some(false)`), or passes it on.
fn carry_use(op: u32) -> Option<bool> {
    // Only what works on registers alone passes it on: a memory access can end the block.
    if op >> 28 != AL || (op >> 26) & 3 != 0 {
        return Some(true);
    }
    let imm = op & (1 << 25) != 0;
    let sets = op & (1 << 20) != 0;
    if !imm && op & 0x90 == 0x90 {
        // A multiply that sets the flags sets this one too.
        let mul = op & 0x0F00_0060 == 0
            && (op >> 22) & 3 != 1
            && (op >> 12) & 15 != 15
            && (op >> 16) & 15 != 15;
        return if !mul {
            Some(true)
        } else if sets {
            Some(false)
        } else {
            None
        };
    }
    let code = (op >> 21) & 15;
    let compare = (8..=11).contains(&code);
    if (compare && !sets) || (!compare && (op >> 12) & 15 == 15) {
        return Some(true);
    }
    // Adding or taking away with the carry, and the turn through it.
    if matches!(code, 5..=7) || (!imm && op & 0xFF0 == 0x060) {
        return Some(true);
    }
    if !sets {
        return None;
    }
    if matches!(code, 2..=4 | 10 | 11) {
        return Some(false);
    }
    // The others take the carry of the shift, where there is one.
    let shifted = if imm {
        op & 0xF00 != 0
    } else {
        op & 0x10 == 0 && op & 0xFE0 != 0
    };
    if shifted {
        Some(false)
    } else {
        None
    }
}

extern "C" fn carry_short(rm: u32, rs: u32, acc: u32, _: u32) -> u32 {
    crate::cpu::mul_carry(crate::cpu::MulKind::Short, rm, rs, acc as u64) as u32
}

extern "C" fn carry_signed(rm: u32, rs: u32, lo: u32, hi: u32) -> u32 {
    crate::cpu::mul_carry(
        crate::cpu::MulKind::Signed,
        rm,
        rs,
        (hi as u64) << 32 | lo as u64,
    ) as u32
}

extern "C" fn carry_unsigned(rm: u32, rs: u32, lo: u32, hi: u32) -> u32 {
    crate::cpu::mul_carry(
        crate::cpu::MulKind::Unsigned,
        rm,
        rs,
        (hi as u64) << 32 | lo as u64,
    ) as u32
}

/// Make the block of guest code at `pc` (in Thumb state if `thumb`).
pub fn compile(bus: &Bus, pc: u32, thumb: bool, table: u32, short: bool) -> Made {
    let a = Asm {
        w: Vec::new(),
        most: bus.buffer_most(pc),
        ..Default::default()
    };
    let mut b = Block {
        a,
        bus,
        table,
        thumb,
        cycles: 0,
        fetches: 0,
        more: 0,
        done: false,
        left: 0,
        start: pc,
        wait: false,
        short,
        links: Vec::new(),
        sites: Vec::new(),
        tight: 0,
        cold: Vec::new(),
        rests: Vec::new(),
    };
    let most = if short { SHORT_MOST } else { MOST };
    // A block is counted to the clock: it ends at the event at the latest, and every
    // instruction but its last before it, which is all the game can tell.
    let least = 0;
    let mut w = Wait {
        ok: !short,
        written: 0,
        read_first: 0,
        flags: 0,
    };
    b.a.prologue();
    let mut at = pc;
    let mut n = 0;
    let mut waits = false;
    // Fast mode: the game's known wait loop (see `idle`) is a wait, whatever it does.
    let idle = bus.fast && bus.idle_loop == pc && !short;
    while n < most && !b.done {
        b.left = most - n - 1;
        b.cycles += bus.code_cost(at, thumb);
        b.fetches += 1;
        if thumb {
            let (op, next) = (bus.peek16(at), bus.peek16(at.wrapping_add(2)));
            let made = thumb_as_arm(op, next, at, bus);
            match made {
                Thumb::Arm(arm, _) if plain(arm) => {}
                Thumb::Const(_, _, 0) => {}
                // Both halves of a call are fetched before it goes.
                Thumb::Call(..) => {
                    b.fetches += 1;
                    b.settle();
                }
                _ => b.settle(),
            }
            match made {
                Thumb::Arm(arm, _) => w.arm(arm),
                Thumb::Const(rd, _, _) => w.write(rd),
                Thumb::Branch(cond, target) => {
                    b.wait = w.ends(cond, target, pc) || (idle && target == pc);
                    waits |= b.wait;
                    w.ok = false;
                }
                _ => w.ok = false,
            }
            let took = b.thumb(op, next, at);
            b.wait = false;
            at = at.wrapping_add(2 * took);
        } else {
            let op = bus.peek32(at);
            if !plain(op) {
                b.settle();
            }
            if op >> 25 & 7 == 5 && op & (1 << 24) == 0 && op >> 28 != 0xF {
                let target = at
                    .wrapping_add(8)
                    .wrapping_add(((op << 8) as i32 >> 6) as u32);
                b.wait = w.ends(op >> 28, target, pc) || (idle && target == pc);
                waits |= b.wait;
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
        b.leave(at, cycles, false);
    }
    for c in std::mem::take(&mut b.cold) {
        b.sites[c.site].cold = b.a.here();
        // (Come to from the stub.)
        b.a.forget();
        b.cold(&c);
    }
    // (With the refill of the pipeline where it jumps to.) A wait keeps to the most any
    // access can take, and none of its accesses leaves it.
    let bound = if waits {
        (b.cycles + b.more + LEAST) | WAIT
    } else {
        b.cycles + b.tight + least
    };
    let rest = |cycles: u32, tight: u32| {
        if waits || tight == NO_REST {
            NO_REST
        } else {
            (b.cycles - cycles + b.tight - tight + least).min(NO_REST - 1)
        }
    };
    for &(word, cycles, tight) in &b.rests {
        let r = rest(cycles, tight);
        b.a.w[word] = 0xE300_C000 | r >> 12 << 16 | r & 0xFFF; // movw r12, #rest
    }
    for i in 0..b.sites.len() {
        b.sites[i].tight = rest(b.sites[i].cycles, b.sites[i].tight);
    }
    Made {
        asm: b.a,
        end: at,
        bound,
        links: b.links,
        sites: b.sites,
    }
}

/// `cmnle r3, #bound`, with `bound` (the most clocks a block takes) made the next number up
/// that an ARM instruction can hold.
fn cmn_bound(bound: u32) -> u32 {
    let (imm, rot) = match bound {
        0..=255 => (bound, 0),
        256..=1020 => (bound.div_ceil(4), 15),
        1021..=4080 => (bound.div_ceil(16), 14),
        _ => (255, 12), // (0xFF00: no block comes near)
    };
    0xD373_0000 | rot << 8 | imm
}

/// The recompiled blocks and the memory they run from.
pub struct Jit {
    exec: exec::Memory,
    stubs: Stubs,
    used: usize,
    /// Each block's start (with bit 0 set in Thumb state) and where its code is.
    blocks: HashMap<u32, usize, Fx>,
    /// The most clocks each can take.
    bounds: HashMap<u32, u32, Fx>,
    /// A wait was run up to the round its event comes in: the interpreter's until then.
    until: u64,
    /// The clock when the block last run began.
    began: u64,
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
    /// Blocks whose code in work memory was written over, kept by their start: a game
    /// that changes its code back and forth (a few words of a loop, a routine loaded over
    /// another) gets the block it had before, with nothing made again.
    stash: HashMap<u32, Vec<Stashed>, Fx>,
    /// How much room each block's code takes (bytes).
    lens: HashMap<u32, usize, Fx>,
    /// The room of blocks thrown away for good (where, and how much), for new ones: a
    /// game that keeps changing its code would fill all the room there is otherwise, and
    /// every block be thrown away to begin again.
    free: Vec<(usize, usize)>,
    /// The cartridge's blocks, where each begins and ends.
    spans: std::collections::BTreeMap<u32, u32>,
    /// How often the processor came to a place inside one of those with no block of its
    /// own (see [`Jit::cold`]).
    came: HashMap<u32, u8, Fx>,
}

/// How often the processor comes to a place inside a block before a block is made there.
const HOT: u8 = 16;

/// The pieces of room kept for new blocks at the most.
const FREE_MOST: usize = 512;

/// A block put by (see `Jit::stash`): where its code is, the most clocks it takes, the
/// guest code it was made from and its branches to others.
struct Stashed {
    at: usize,
    len: usize,
    bound: u32,
    source: Vec<u16>,
    outgoing: Vec<(usize, u32)>,
}

/// The versions of a block kept at the most.
const STASHED: usize = 8;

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

/// What a wait's bound is over the most it is counted to take.
const LEAST: u32 = 32;

/// Whether code at `pc` is made into blocks: in the cartridge or work memory.
pub fn compiles(pc: u32) -> bool {
    matches!(pc >> 24, 2 | 3 | 8..=0xD)
}

type Entry = extern "C" fn(*mut Cpu, *mut Bus) -> u32;

impl Jit {
    pub fn new() -> Option<Jit> {
        let exec = exec::Memory::new(ROOM)?;
        let stubs = Stubs {
            table: Box::new([0; KINDS * 256]),
            made_for: None,
        };
        Some(Jit {
            exec,
            stubs,
            used: STUB_ROOM,
            blocks: HashMap::with_hasher(Fx),
            bounds: HashMap::with_hasher(Fx),
            until: 0,
            began: 0,
            pages: vec![Vec::new(); crate::bus::CODE_PAGES],
            incoming: Default::default(),
            outgoing: Default::default(),
            verify: std::env::var_os("INKBOY_GBA_CHECK").is_some(),
            trusted: Default::default(),
            bad: Default::default(),
            log: Vec::new(),
            sources: Default::default(),
            sites: Default::default(),
            stash: Default::default(),
            lens: Default::default(),
            free: Vec::new(),
            spans: Default::default(),
            came: Default::default(),
        })
    }

    /// How much code is made (bytes).
    pub fn used_bytes(&self) -> usize {
        self.used
    }

    /// Throw away every block.
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.bounds.clear();
        self.incoming.clear();
        self.outgoing.clear();
        self.trusted.clear();
        self.sources.clear();
        self.sites.clear();
        self.stash.clear();
        self.lens.clear();
        self.free.clear();
        self.spans.clear();
        self.came.clear();
        self.used = STUB_ROOM;
        self.pages.iter_mut().for_each(|p| p.clear());
        // (They count what memory costs, which may be why all goes.)
        self.stubs.made_for = None;
    }

    /// Throw away the blocks made from pages that were written to.
    pub fn forget(&mut self, bus: &mut Bus) {
        if bus.waits_changed {
            bus.waits_changed = false;
            self.clear();
            bus.no_code();
            return;
        }
        while let Some(p) = bus.dirty.pop() {
            bus.dirtied = bus.dirtied.wrapping_add(1);
            let p = p as usize;
            let mut kept = Vec::new();
            for key in std::mem::take(&mut self.pages[p]) {
                let Some(code) = self.sources.get(&key) else {
                    continue;
                };
                let start = key & !(1 | SHORT);
                // Data written next to code is common: the code itself stays.
                if *code == source(bus, start, start + code.len() as u32 * 2) {
                    kept.push(key);
                } else {
                    let at = self.blocks.remove(&key);
                    let source = self.sources.remove(&key);
                    self.trusted.remove(&key);
                    if let (Some(at), Some(source), false) = (at, source, self.verify) {
                        let bound = self.bounds.get(&key).copied().unwrap_or(0);
                        let outgoing = self.outgoing.remove(&key).unwrap_or_default();
                        let len = self.lens.remove(&key).unwrap_or(0);
                        let kept = self.stash.entry(key).or_default();
                        let gone = (kept.len() >= STASHED).then(|| kept.remove(0));
                        kept.push(Stashed {
                            at,
                            len,
                            bound,
                            source,
                            outgoing,
                        });
                        if let Some(gone) = gone {
                            // Its branches to others are no more: nothing is to be put
                            // in where they were, which a new block may be made over.
                            for (site, target) in &gone.outgoing {
                                if let Some(from) = self.incoming.get_mut(target) {
                                    from.retain(|(s, _)| s != site);
                                }
                            }
                            if gone.len != 0 && self.free.len() < FREE_MOST {
                                self.free.push((gone.at, gone.len));
                            }
                        }
                    }
                    // New code there may be right where the old was not.
                    self.bad.remove(&key);
                    // Branches to it go back to the dispatcher, as when they were made.
                    for &(site, _) in self.incoming.get(&key).into_iter().flatten() {
                        self.exec.write(site, &[branch(site, site + 4)]);
                    }
                }
            }
            // The words of the page code is still made from.
            bus.code_units[p] = 0;
            for key in &kept {
                let start = key & !(1 | SHORT);
                let end = start + self.sources.get(key).map_or(0, |c| c.len() as u32 * 2);
                for a in (start & !3..end).step_by(4) {
                    if code_page(a) == Some(p) {
                        bus.code_units[p] |= 1 << ((a & 0xFF) >> 2);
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
    pub fn run(&mut self, cpu: &mut Cpu, bus: &mut Bus, short: bool) -> u32 {
        let (cycles, waited) = self.run_once(cpu, bus, short);
        // A wait going round again: nothing changes before the next event. Whole rounds
        // go by, as many as end before it (when this run was one round and no more: it
        // came here from no other block); the round the event comes in is the
        // interpreter's, an instruction at a time, so the event comes after the
        // instruction it would and the next one sees what it changed.
        if waited {
            bus.cycles += cycles as u64;
            if bus.fast {
                // (Fast mode: on to the event, whole rounds or not.)
                bus.cycles = bus.cycles.max(bus.wake_at());
            } else if bus.before == 0 {
                let round = (bus.cycles - self.began).max(1);
                // (A line going by is an event to a wait: it may be what it waits for.)
                let due = bus.wake_at();
                bus.cycles += due.saturating_sub(bus.cycles) / round * round;
                self.until = due;
            }
            return 0;
        }
        cycles
    }

    /// Whether something the game sees to the clock (see `Bus::exact_at`) may come before
    /// the block at the processor's place is over: the interpreter goes up to it then.
    pub fn near(&self, bus: &mut Bus, cpu: &Cpu) -> Near {
        // (Fast mode: whatever is due comes at the end of the block; a wait goes on to
        // the event, see `run`.)
        if bus.fast {
            return Near::No;
        }
        if bus.cycles < self.until {
            return Near::Yes;
        }
        if bus.exact_stale {
            bus.set_exact();
        }
        // (Any event is what a wait waits for: it stops short of them all.)
        let most = bus.cycles + bus.slack as u64;
        if most <= bus.exact_at && most < bus.wake_at() {
            return Near::No;
        }
        let near = match self.bounds.get(&(cpu.next | cpu.thumb() as u32)) {
            Some(&bound) if bound & WAIT != 0 => {
                return if bus.cycles + (bound & !WAIT) as u64 > bus.wake_at() {
                    Near::Yes
                } else {
                    Near::No
                };
            }
            Some(&bound) => bus.cycles + bound as u64 > bus.exact_at,
            // In the middle of a block already: no new one from here.
            None => most > bus.exact_at,
        };
        match near {
            false => Near::No,
            // (Checking a block against the interpreter is for the blocks themselves.)
            true if self.verify => Near::Yes,
            true => Near::Short,
        }
    }

    /// Whether the short block at the processor's place (made first if need be) ends
    /// before whatever the game sees to the clock next.
    pub fn short(&mut self, bus: &mut Bus, cpu: &Cpu) -> bool {
        let key = cpu.next | cpu.thumb() as u32 | SHORT;
        if !self.blocks.contains_key(&key) {
            self.make(bus, cpu.next, cpu.thumb(), key);
        }
        bus.cycles + self.bounds[&key] as u64 <= bus.exact_at
    }

    /// Whether the block at the processor's place is yet to be checked (made first if
    /// need be), or was found wrong.
    /// The processor is inside a block of the cartridge's, at a place with no block of its
    /// own, and has seldom been: the interpreter's, an instruction. An event leaves the
    /// processor anywhere, and a block made for each such place (the rest of the block it
    /// is in, made again) fills the room with copies seldom run again; a place come to
    /// often, as a loop's head is, gets its block.
    fn cold(&mut self, cpu: &Cpu) -> bool {
        let pc = cpu.next;
        if pc < 0x0800_0000 || self.verify {
            return false;
        }
        let key = pc | cpu.thumb() as u32;
        let inside = self
            .spans
            .range(..pc)
            .next_back()
            .is_some_and(|(_, end)| pc < *end);
        if !inside {
            return false;
        }
        if self.came.len() > 1 << 16 {
            self.came.clear();
        }
        let n = self.came.entry(key).or_insert(0);
        *n += 1;
        if *n >= HOT {
            self.came.remove(&key);
            return false;
        }
        true
    }

    pub fn status(&mut self, bus: &mut Bus, cpu: &Cpu) -> (bool, bool) {
        let key = cpu.next | cpu.thumb() as u32;
        if self.bad.contains(&key) {
            return (false, true);
        }
        if !self.blocks.contains_key(&key) {
            // (Left to the interpreter as a wrong block is.)
            if self.cold(cpu) {
                return (false, true);
            }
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
        let Some(&at) = self.blocks.get(&key) else {
            return;
        };
        for &(site, target) in self.outgoing.get(&key).into_iter().flatten() {
            if self.trusted.contains(&target) {
                if let Some(&to) = self.blocks.get(&target) {
                    let bound = self.bounds.get(&target).map_or(0, |b| b & !WAIT);
                    self.exec.write(site - 8, &[cmn_bound(bound)]);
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
        let bound = self.bounds.get(&key).map_or(0, |b| b & !WAIT);
        for site in from {
            self.exec.write(site - 8, &[cmn_bound(bound)]);
            self.exec.write(site, &[branch(site, at + ENTRY)]);
        }
    }

    /// Run the block at the processor's place once (with what it goes on to, if trusted);
    /// gives the clocks it took, and whether it was a wait going round again (the caller
    /// skips to the next event).
    pub fn run_once(&mut self, cpu: &mut Cpu, bus: &mut Bus, short: bool) -> (u32, bool) {
        // A jump the interpreter (or an interrupt) made: the pipeline's refill is counted
        // by whoever jumps. Then what the bus was last used for, on the first fetch.
        if cpu.flushed {
            cpu.fill(bus);
        }
        // (Blocks reach the bus from the processor's registers.)
        assert_eq!(
            bus as *const Bus as usize - cpu as *const Cpu as usize,
            bus_at() as usize
        );
        let pc = cpu.next;
        bus.settle_fetch(pc, cpu.thumb());
        let key = pc | cpu.thumb() as u32 | if short { SHORT } else { 0 };
        let at = match self.blocks.get(&key) {
            Some(at) => *at,
            None => self.make(bus, pc, cpu.thumb(), key),
        };
        let now = (
            bus.ewram_ptr() as usize,
            bus.iwram_ptr() as usize,
            bus.code_pages.as_ptr() as usize,
            bus.rom.as_ptr() as usize,
        );
        if self.stubs.made_for != Some(now) {
            self.stubs.make(&mut self.exec, bus);
        }
        bus.stop = false;
        bus.tally[1] = bus.tally[1].wrapping_add(1);
        if bus.exact_stale {
            bus.set_exact();
        }
        bus.relink();
        // What a read of nothing gives: near enough, the code where the block starts.
        bus.prefetch = pc.wrapping_add(if cpu.thumb() { 4 } else { 8 });
        bus.prefetch_thumb = cpu.thumb();
        self.began = bus.cycles;
        let f: Entry = unsafe { std::mem::transmute(self.exec.at(at)) };
        let back = if bus.timed && bus.tally[1] & 15 == 0 {
            let t = std::time::Instant::now();
            let back = f(cpu, bus);
            bus.spent[0] += t.elapsed().as_nanos() as u64 * 16;
            back
        } else {
            f(cpu, bus)
        };
        // Its jumps' refills are counted: nothing is left for the interpreter to refill.
        cpu.flushed = false;
        // What the stubs' slow ways noted is counted already, in the blocks.
        bus.nonseq = back & LATE != 0;
        bus.cut = false;
        let mut cycles = back & !(REFILL | WAITED | LATE);
        if back & REFILL != 0 {
            cycles += bus.refill_cost(cpu.next, cpu.thumb());
            bus.credit = 0;
        }
        (cycles, back & WAITED != 0)
    }

    /// The block put by for `key` that was made from what is in memory now, back in its
    /// place: where its code is.
    fn revive(&mut self, bus: &mut Bus, pc: u32, key: u32) -> Option<usize> {
        let kept = self.stash.get_mut(&key)?;
        let i = kept.iter().position(|k| {
            k.source
                .iter()
                .zip((pc..).step_by(2))
                .all(|(h, a)| *h == bus.peek16(a))
        })?;
        let Stashed {
            at,
            len,
            bound,
            source,
            outgoing,
        } = kept.remove(i);
        self.lens.insert(key, len);
        let end = pc + source.len() as u32 * 2;
        self.blocks.insert(key, at);
        self.bounds.insert(key, bound);
        self.outgoing.insert(key, outgoing);
        self.sources.insert(key, source);
        self.checked(key, None);
        self.from_pages(bus, key, pc, end);
        Some(at)
    }

    /// The block `key` was made from work memory, `pc` up to `end`: a write there throws
    /// it away.
    fn from_pages(&mut self, bus: &mut Bus, key: u32, pc: u32, end: u32) {
        let mut a = pc & !0xFF;
        while a < end {
            if let Some(p) = code_page(a) {
                self.pages[p].push(key);
            }
            a = a.wrapping_add(0x100);
        }
        bus.code_from(pc, end);
    }

    fn make(&mut self, bus: &mut Bus, pc: u32, thumb: bool, key: u32) -> usize {
        if let Some(at) = self.revive(bus, pc, key) {
            return at;
        }
        let mut made = compile(
            bus,
            pc,
            thumb,
            self.stubs.table.as_ptr() as u32,
            key & SHORT != 0,
        );
        bus.tally[4] = bus.tally[4].wrapping_add(1);
        let bytes = (made.asm.w.len() * 4).next_multiple_of(16);
        // Where a block thrown away was, if one had the room; else after the last.
        let (at, len) = match self.free.iter().position(|&(_, room)| room >= bytes) {
            Some(i) => {
                let (at, room) = self.free[i];
                if room - bytes >= 64 {
                    self.free[i] = (at + bytes, room - bytes);
                    (at, bytes)
                } else {
                    self.free.swap_remove(i);
                    (at, room)
                }
            }
            None => {
                if self.used + bytes > ROOM {
                    self.clear();
                }
                self.used += bytes;
                (self.used - bytes, bytes)
            }
        };
        self.lens.insert(key, len);
        if key & SHORT == 0 && pc >= 0x0800_0000 {
            if self
                .spans
                .range(..pc)
                .next_back()
                .is_some_and(|(_, end)| pc < *end)
            {
                bus.tally[9] = bus.tally[9].wrapping_add(1);
            }
            self.spans.insert(pc, made.end);
        }
        let thumb_bit = thumb;
        for &MadeSite {
            ptr,
            r15,
            cycles,
            how,
            tight: rest,
            cold,
        } in &made.sites
        {
            let fetch = bus.code_cost(r15, thumb_bit);
            let alt = if cold == 0 {
                0
            } else {
                self.exec.at(at + cold * 4) as u32
            };
            let most = made.asm.most;
            // The cartridge read as data, the plain way: from code through the prefetch
            // buffer, the access its instruction's last, with the fetch after it next.
            let plain = most != 0 && how & (LAST | SEQ) == LAST | SEQ;
            let s = bus.seq16(r15) as usize;
            let last_clock = if plain && s < LAST_CLOCK.len() {
                LAST_CLOCK[s].as_ptr() as u32
            } else {
                0
            };
            let more = bus.nonseq_more(r15, thumb_bit);
            let r7_after = (-(most as i32) - (how >> 8) as i32) as u32;
            let site = self.sites.put(Site {
                r15,
                cycles,
                thumb: thumb_bit,
                most,
                fetch,
                how,
                rest,
                alt,
                last_clock,
                more,
                r7_after,
            }) as u32;
            made.asm.w[ptr] |= (site >> 12 & 0xF) << 16 | (site & 0xFFF);
            made.asm.w[ptr + 1] |= (site >> 28) << 16 | (site >> 16 & 0xFFF);
        }
        self.exec.write(at, &made.asm.w);
        self.blocks.insert(key, at);
        self.bounds.insert(key, made.bound);
        if made.bound & !WAIT > bus.slack {
            bus.slack = made.bound & !WAIT;
            bus.exact_stale = true;
        }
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
        self.from_pages(bus, key, pc, made.end);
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
            (base != libc::MAP_FAILED).then_some(Memory {
                base: base as *mut u8,
            })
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
        let made = compile(&bus, 0x0800_0000, false, 0, false);
        let w = &made.asm.w;
        // Each runs whole or not at all: jumped over on the opposite condition, then the
        // instruction and the store of its result (when it is not straight into a register
        // kept for the game's), neither asking the condition again. (The game's r0 is in
        // r4 and its r1 in r5.)
        for (skip, op, store) in [
            (
                0x1A00_0000,
                0xE0B4_3004,
                Some(0xE580_3000 | CTX << 16 | 5 * 4),
            ),
            (0x0A00_0000, 0xE254_5064, None),
        ] {
            let at = w
                .iter()
                .position(|x| *x == op)
                .expect("the instruction, always run");
            assert_eq!(
                w[at - 1] & 0xFF00_0000,
                skip,
                "jumped over on the opposite condition"
            );
            if let Some(store) = store {
                assert_eq!(
                    w[at + 1],
                    store,
                    "its result stored whatever the flags are now"
                );
            }
            // The jump lands right after the instruction and its store.
            assert_eq!(w[at - 1] & 0x00FF_FFFF, store.is_some() as u32);
        }
    }
}
