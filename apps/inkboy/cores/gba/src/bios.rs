//! The BIOS's software interrupts, done here in place of Nintendo's BIOS, which is not ours
//! to ship: the arithmetic, the copies, the decompressors, waiting for interrupts.

use crate::bus::Bus;
use crate::cpu::{Cpu, MODE_IRQ, MODE_SVC, MODE_SYS};

/// Do software interrupt `n` for the processor, as the BIOS would.
pub fn call(cpu: &mut Cpu, bus: &mut Bus, n: u8) {
    // A call costs what the BIOS's way in and out does (as mGBA measured it): its own
    // clocks, reading the call's number, and the refill on the way back; the waits for
    // an interrupt are counted as they go.
    let (back, thumb) = (cpu.next, cpu.thumb());
    if (0x02..=0x03).contains(&n) && bus.halt_back {
        // The BIOS's way out of a halt, once woken (see `halt`), by mGBA's suite.
        bus.idle(15);
    } else if (0x02..=0x05).contains(&n) {
        bus.idle(20);
    } else {
        // (mGBA's figure counts the three accesses' waits only: their own clocks less.)
        bus.idle(42 + bus.read_cost16(back) as u64 + bus.refill_cost(back, thumb) as u64);
    }
    let r = &mut cpu.r;
    match n {
        0x00 => soft_reset(cpu, bus),
        0x01 => ram_reset(bus, r[0]),
        0x02 | 0x03 => halt(cpu, bus),
        0x04 => {
            let (discard, want) = (r[0] != 0, r[1] as u16);
            intr_wait(cpu, bus, discard, want);
        }
        0x05 => {
            r[0] = 1;
            r[1] = 1;
            intr_wait(cpu, bus, true, 1);
        }
        0x06 => bus.idle(div(r, r[0] as i32, r[1] as i32)),
        0x07 => bus.idle(div(r, r[1] as i32, r[0] as i32)),
        0x08 => {
            let (root, clocks) = sqrt(r[0]);
            r[0] = root;
            bus.idle(clocks);
        }
        0x09 => {
            let (v, a, b, clocks) = arctan(r[0] as i32);
            (r[0], r[1], r[3]) = (v as u32, a as u32, b as u32);
            bus.idle(clocks);
        }
        0x0A => {
            let (v, a) = arctan2(r[0] as i32, r[1] as i32);
            r[0] = v as u32 & 0xFFFF;
            bus.idle(match a {
                Some((a, clocks)) => {
                    r[1] = a as u32;
                    clocks
                }
                None => 11,
            });
            r[3] = 0x170;
        }
        0x0B => cpu_set(bus, r[0], r[1], r[2]),
        0x0C => cpu_fast_set(bus, r[0], r[1], r[2]),
        0x0D => {
            r[0] = 0xBAAE_187F;
            r[1] = 1;
            r[3] = 0x4000;
        }
        0x0E => bg_affine(bus, r[0], r[1], r[2]),
        0x0F => obj_affine(bus, r[0], r[1], r[2], r[3]),
        // The unpackers leave where they stopped reading and writing in r0 and r1, as
        // the BIOS's do (a game may go on from there); none reads from the BIOS or below.
        0x10..=0x18 if r[0] & 0x0E00_0000 == 0 => {}
        0x10 => (r[0], r[1]) = bit_unpack(bus, r[0], r[1], r[2]),
        0x11 | 0x12 => {
            (r[0], r[1]) = lz77(bus, r[0], r[1], n == 0x12);
            r[3] = 0;
        }
        0x13 => (r[0], r[1]) = huffman(bus, r[0], r[1]),
        0x14 => (r[0], r[1]) = run_length(bus, r[0], r[1], false),
        0x15 => (r[0], r[1]) = run_length(bus, r[0], r[1], true),
        0x16 => (r[0], r[1]) = diff8(bus, r[0], r[1], false),
        0x17 => (r[0], r[1]) = diff8(bus, r[0], r[1], true),
        0x18 => (r[0], r[1]) = diff16(bus, r[0], r[1]),
        0x19 => {
            let level = if r[0] != 0 { 0x200u16 } else { 0 };
            let v = (bus.load16(0x0400_0088) & !0x3FF) | level;
            bus.store16(0x0400_0088, v);
        }
        0x1F => {
            let freq = bus.load32(r[0].wrapping_add(4)) as f64;
            let key = 180.0 - r[1] as f64 - r[2] as f64 / 256.0;
            r[0] = (freq / 2f64.powf(key / 12.0)) as u32;
        }
        _ => {}
    }
    bus.after_swi();
}

/// The BIOS's division of `a` by `b`; the clocks it takes, by how many steps.
fn div(r: &mut [u32; 16], a: i32, b: i32) -> u64 {
    if b == 0 {
        r[0] = if a < 0 { u32::MAX } else { 1 };
        r[1] = a as u32;
        r[3] = 1;
    } else {
        let q = a.wrapping_div(b);
        r[0] = q as u32;
        r[1] = a.wrapping_rem(b) as u32;
        r[3] = q.unsigned_abs();
    }
    let loops = (b.leading_zeros() as i32 - a.leading_zeros() as i32).max(1) as u64;
    4 + 13 * loops + 7
}

/// The BIOS's square root of `x`, and the clocks it takes (its steps as mGBA counts them).
fn sqrt(x: u32) -> (u32, u64) {
    if x == 0 {
        return (0, 53);
    }
    let mut c = 15u64;
    let (mut upper, mut bound) = (x, 1u32);
    while bound < upper {
        upper >>= 1;
        bound <<= 1;
        c += 6;
    }
    loop {
        c += 6;
        upper = x;
        let mut accum = 0u32;
        let mut lower = bound;
        loop {
            c += 5;
            let old = lower;
            if lower <= upper >> 1 {
                lower <<= 1;
            }
            if old >= upper >> 1 {
                break;
            }
        }
        loop {
            c += 8;
            accum <<= 1;
            if upper >= lower {
                accum += 1;
                upper -= lower;
            }
            if lower == bound {
                break;
            }
            lower >>= 1;
        }
        let old = bound;
        bound = bound.wrapping_add(accum) >> 1;
        if bound >= old {
            return (old, c);
        }
    }
}

/// How long a multiply whose result is `r` takes, by how wide `r` is.
fn mul_wait(r: i32) -> u64 {
    let top = |m: u32| (r as u32 & m) == m || r as u32 & m == 0;
    if top(0xFFFF_FF00) {
        1
    } else if top(0xFFFF_0000) {
        2
    } else if top(0xFF00_0000) {
        3
    } else {
        4
    }
}

/// The BIOS's arctangent of `x` (1.14 fixed point), and what it leaves in r1 and r3: the
/// square it works from and the last step of its series.
fn arctan(x: i32) -> (i32, i32, i32, u64) {
    let a = -(x.wrapping_mul(x) >> 14);
    let mut c = 37 + mul_wait(x.wrapping_mul(x)) + mul_wait(0xA9i32.wrapping_mul(a));
    let mut b = (0xA9i32.wrapping_mul(a) >> 14) + 0x390;
    for k in [0x91C, 0xFB6, 0x16AA, 0x2081, 0x3651, 0xA2F9] {
        c += mul_wait(b.wrapping_mul(a));
        b = (b.wrapping_mul(a) >> 14) + k;
    }
    ((x.wrapping_mul(b) >> 16) as i16 as i32, a, b, c)
}

/// The BIOS's angle of `x, y`, and what it leaves in r1 and the clocks it takes (when it
/// works one out).
fn arctan2(x: i32, y: i32) -> (i32, Option<(i32, u64)>) {
    if y == 0 {
        return (if x >= 0 { 0 } else { 0x8000 }, None);
    }
    if x == 0 {
        return (if y >= 0 { 0x4000 } else { 0xC000 }, None);
    }
    let at = |n: i32, d: i32| {
        let (v, a, _, c) = arctan(n.wrapping_shl(14).wrapping_div(d));
        (v, (a, c))
    };
    let (v, a, add, neg) = if y >= 0 {
        if x >= 0 && x >= y {
            let (v, a) = at(y, x);
            (v, a, 0, false)
        } else if x < 0 && -x >= y {
            let (v, a) = at(y, x);
            (v, a, 0x8000, false)
        } else {
            let (v, a) = at(x, y);
            (v, a, 0x4000, true)
        }
    } else if x <= 0 && -x > -y {
        let (v, a) = at(y, x);
        (v, a, 0x8000, false)
    } else if x > 0 && x >= -y {
        let (v, a) = at(y, x);
        (v, a, 0x10000, false)
    } else {
        let (v, a) = at(x, y);
        (v, a, 0xC000, true)
    };
    (if neg { add - v } else { v + add }, Some(a))
}

/// Wait for one of the interrupts `want`, flagged by the game's handler at 0x03007FF8;
/// with `discard`, forget any that came before. The processor halts and calls again when
/// woken (the interrupt handled), so the wait goes on until one comes.
fn intr_wait(cpu: &mut Cpu, bus: &mut Bus, discard: bool, want: u16) {
    let check = bus.load16(0x0300_7FF8);
    if discard && !bus.waiting {
        bus.store16(0x0300_7FF8, check & !want);
    } else if check & want != 0 {
        bus.store16(0x0300_7FF8, check & !want);
        bus.waiting = false;
        // The BIOS's own way out of its wait, by mGBA's suite: its timers are set by it.
        bus.idle(23);
        return;
    }
    bus.waiting = true;
    // Interrupts on, halt, and come back to this same call once woken.
    bus.store8(0x0400_0208, 1);
    bus.halted = true;
    let back = if cpu.thumb() { 2 } else { 4 };
    cpu.jump(cpu.next.wrapping_sub(back));
}

/// Halt: the processor stands still until an interrupt is asked for. The interrupt is
/// handled inside the call, and the BIOS's way out of it comes after: the call is made
/// again once woken, and takes that time then.
fn halt(cpu: &mut Cpu, bus: &mut Bus) {
    if std::mem::take(&mut bus.halt_back) {
        return;
    }
    bus.halt_back = true;
    bus.halted = true;
    let back = if cpu.thumb() { 2 } else { 4 };
    cpu.jump(cpu.next.wrapping_sub(back));
}

fn soft_reset(cpu: &mut Cpu, bus: &mut Bus) {
    let to_ram = bus.load8(0x0300_7FFA) != 0;
    for a in (0x0300_7E00..0x0300_8000).step_by(4) {
        bus.store32(a, 0);
    }
    let thumb = cpu.cpsr & crate::cpu::T;
    cpu.cpsr &= !thumb;
    cpu.set_mode(MODE_SVC);
    cpu.r[13] = 0x0300_7FE0;
    cpu.r[14] = 0;
    cpu.spsr = 0;
    cpu.set_mode(MODE_IRQ);
    cpu.r[13] = 0x0300_7FA0;
    cpu.r[14] = 0;
    cpu.spsr = 0;
    cpu.set_mode(MODE_SYS);
    cpu.r[13] = 0x0300_7F00;
    for i in 0..13 {
        cpu.r[i] = 0;
    }
    cpu.r[14] = 0;
    cpu.jump(if to_ram { 0x0200_0000 } else { 0x0800_0000 });
}

fn ram_reset(bus: &mut Bus, flags: u32) {
    let clear = |bus: &mut Bus, from: u32, len: u32| {
        for a in (from..from + len).step_by(4) {
            bus.store32(a, 0);
        }
    };
    if flags & 1 != 0 {
        clear(bus, 0x0200_0000, 0x40000);
    }
    if flags & 2 != 0 {
        clear(bus, 0x0300_0000, 0x7E00);
    }
    if flags & 4 != 0 {
        clear(bus, 0x0500_0000, 0x400);
    }
    if flags & 8 != 0 {
        clear(bus, 0x0600_0000, 0x18000);
    }
    if flags & 0x10 != 0 {
        clear(bus, 0x0700_0000, 0x400);
    }
    if flags & 0x80 != 0 {
        for a in (0x0400_0000..0x0400_0060).step_by(2) {
            bus.store16(a, 0);
        }
        bus.store16(0x0400_0000, 0x80);
        for a in (0x0400_00B0..0x0400_0110).step_by(2) {
            bus.store16(a, 0);
        }
        bus.store16(0x0400_0200, 0);
        bus.store16(0x0400_0208, 0);
        // Affine backgrounds back to one to one.
        for a in [0x0400_0020u32, 0x0400_0026, 0x0400_0030, 0x0400_0036] {
            bus.store16(a, 0x100);
        }
    }
}

/// CpuSet; `per` is what the BIOS's loop takes besides the accesses, a unit at a time
/// (CpuFastSet copies eight words a time, so its loop's cost is spread over them).
fn copy(bus: &mut Bus, mut src: u32, mut dst: u32, ctrl: u32, per: u64) {
    let count = ctrl & 0x1F_FFFF;
    let fill = ctrl & (1 << 24) != 0;
    let word = ctrl & (1 << 26) != 0;
    if src < 0x0200_0000 {
        return;
    }
    // Its way in, and then each unit: read, written, and the loop round them, each access
    // as long as the memory makes it.
    bus.idle(10 + count as u64 * per);
    // The addresses go to the bus as they are: memory ignores their low bits, but the
    // save's 8-bit memory sees them, and a halfword read from an odd address is turned
    // round as the processor's own.
    if word {
        let v = bus.read32(src);
        for _ in 0..count {
            let x = if fill { v } else { bus.read32(src) };
            bus.write32(dst, x);
            dst = dst.wrapping_add(4);
            if !fill {
                src = src.wrapping_add(4);
            }
        }
    } else {
        let half = |bus: &mut Bus, at: u32| {
            let v = bus.read16(at);
            if at & 1 != 0 {
                v >> 8
            } else {
                v
            }
        };
        let v = half(bus, src);
        for _ in 0..count {
            let x = if fill { v } else { half(bus, src) };
            bus.write16(dst, x);
            dst = dst.wrapping_add(2);
            if !fill {
                src = src.wrapping_add(2);
            }
        }
    }
}

fn cpu_set(bus: &mut Bus, src: u32, dst: u32, ctrl: u32) {
    copy(bus, src, dst, ctrl, 6);
}

fn cpu_fast_set(bus: &mut Bus, src: u32, dst: u32, ctrl: u32) {
    let count = (ctrl & 0x1F_FFFF).div_ceil(8) * 8;
    copy(bus, src, dst, (ctrl & (1 << 24)) | (1 << 26) | count, 1);
}

fn sin_cos(theta: u32) -> (i32, i32) {
    let a = (theta >> 8) as f64 * std::f64::consts::TAU / 256.0;
    ((a.sin() * 16384.0) as i32, (a.cos() * 16384.0) as i32)
}

fn bg_affine(bus: &mut Bus, mut src: u32, mut dst: u32, n: u32) {
    for _ in 0..n {
        let ox = bus.load32(src) as i32;
        let oy = bus.load32(src + 4) as i32;
        let cx = bus.load16(src + 8) as i16 as i32;
        let cy = bus.load16(src + 10) as i16 as i32;
        let sx = bus.load16(src + 12) as i16 as i32;
        let sy = bus.load16(src + 14) as i16 as i32;
        let (sin, cos) = sin_cos(bus.load16(src + 16) as u32);
        let pa = (sx * cos) >> 14;
        let pb = -((sx * sin) >> 14);
        let pc = (sy * sin) >> 14;
        let pd = (sy * cos) >> 14;
        bus.store16(dst, pa as u16);
        bus.store16(dst + 2, pb as u16);
        bus.store16(dst + 4, pc as u16);
        bus.store16(dst + 6, pd as u16);
        bus.store32(dst + 8, (ox - (pa * cx + pb * cy)) as u32);
        bus.store32(dst + 12, (oy - (pc * cx + pd * cy)) as u32);
        src += 20;
        dst += 16;
    }
}

fn obj_affine(bus: &mut Bus, mut src: u32, mut dst: u32, n: u32, step: u32) {
    for _ in 0..n {
        let sx = bus.load16(src) as i16 as i32;
        let sy = bus.load16(src + 2) as i16 as i32;
        let (sin, cos) = sin_cos(bus.load16(src + 4) as u32);
        let m = [
            (sx * cos) >> 14,
            -((sx * sin) >> 14),
            (sy * sin) >> 14,
            (sy * cos) >> 14,
        ];
        for v in m {
            bus.store16(dst, v as u16);
            dst = dst.wrapping_add(step);
        }
        src += 8;
    }
}

fn bit_unpack(bus: &mut Bus, mut src: u32, mut dst: u32, info: u32) -> (u32, u32) {
    let len = bus.load16(info) as u32;
    let from = bus.load8(info + 2) as u32;
    let to = bus.load8(info + 3) as u32;
    let off = bus.load32(info + 4);
    let (offset, zero) = (off & 0x7FFF_FFFF, off >> 31 != 0);
    if !matches!(from, 1 | 2 | 4 | 8) || !matches!(to, 1 | 2 | 4 | 8 | 16 | 32) {
        return (src, dst);
    }
    let (mut out, mut bits) = (0u32, 0u32);
    for _ in 0..len {
        let b = bus.load8(src) as u32;
        src += 1;
        let mut shift = 0;
        while shift < 8 {
            let v = (b >> shift) & ((1 << from) - 1);
            let v = if v != 0 || zero { v + offset } else { 0 };
            out |= (v & if to == 32 { u32::MAX } else { (1 << to) - 1 }) << bits;
            bits += to;
            if bits >= 32 {
                bus.store32(dst, out);
                dst += 4;
                out = 0;
                bits = 0;
            }
            shift += from;
        }
    }
    (src, dst)
}

/// Write decompressed bytes: to video memory a halfword at a time, as the BIOS does.
fn emit(bus: &mut Bus, dst: u32, out: &[u8], vram: bool) -> u32 {
    if vram {
        // A halfword at a time: a last odd byte is not written.
        for (i, pair) in out.chunks_exact(2).enumerate() {
            bus.store16(dst + i as u32 * 2, pair[0] as u16 | (pair[1] as u16) << 8);
        }
    } else {
        for (i, b) in out.iter().enumerate() {
            bus.store8(dst + i as u32, *b);
        }
    }
    bus.idle(out.len() as u64);
    dst + out.len() as u32
}

fn lz77(bus: &mut Bus, mut src: u32, dst: u32, vram: bool) -> (u32, u32) {
    let size = (bus.load32(src) >> 8) as usize;
    src += 4;
    if size > 0x40000 {
        return (src, dst);
    }
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let flags = bus.load8(src);
        src += 1;
        for i in 0..8 {
            if out.len() >= size {
                break;
            }
            if flags & (0x80 >> i) == 0 {
                out.push(bus.load8(src));
                src += 1;
            } else {
                let (a, b) = (bus.load8(src) as usize, bus.load8(src + 1) as usize);
                src += 2;
                let len = (a >> 4) + 3;
                let disp = ((a & 15) << 8 | b) + 1;
                for _ in 0..len {
                    let v = if disp <= out.len() {
                        out[out.len() - disp]
                    } else {
                        0
                    };
                    out.push(v);
                }
            }
        }
    }
    out.truncate(size);
    (src, emit(bus, dst, &out, vram))
}

fn run_length(bus: &mut Bus, mut src: u32, dst: u32, vram: bool) -> (u32, u32) {
    let size = (bus.load32(src & !3) >> 8) as usize;
    src += 4;
    if size > 0x40000 {
        return (src, dst);
    }
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let f = bus.load8(src) as usize;
        src += 1;
        if f & 0x80 != 0 {
            let v = bus.load8(src);
            src += 1;
            out.extend(std::iter::repeat_n(v, (f & 0x7F) + 3));
        } else {
            for _ in 0..(f & 0x7F) + 1 {
                out.push(bus.load8(src));
                src += 1;
            }
        }
    }
    out.truncate(size);
    // The BIOS fills on with zeros to a whole word.
    out.resize(size.next_multiple_of(4), 0);
    (src, emit(bus, dst, &out, vram))
}

fn huffman(bus: &mut Bus, src: u32, dst: u32) -> (u32, u32) {
    let src = src & !3;
    let header = bus.load32(src);
    let bits = header & 15;
    let size = (header >> 8) as usize;
    if !(bits == 4 || bits == 8) || size > 0x40000 {
        return (src, dst);
    }
    let tree = src + 4;
    let tree_size = (bus.load8(tree) as u32 + 1) * 2;
    let mut stream = tree + tree_size;
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let (mut acc, mut nbits) = (0u32, 0u32);
    let mut node_at = tree + 1;
    let mut node = bus.load8(node_at);
    'outer: while out.len() < size {
        let word = bus.load32(stream);
        stream += 4;
        for i in (0..32).rev() {
            let bit = (word >> i) & 1;
            let next = (node_at & !1) + (node as u32 & 0x3F) * 2 + 2;
            let leaf = node & if bit == 0 { 0x80 } else { 0x40 } != 0;
            node_at = next + bit;
            node = bus.load8(node_at);
            if leaf {
                acc |= (node as u32) << nbits;
                nbits += bits;
                node_at = tree + 1;
                node = bus.load8(node_at);
                if nbits == 8 {
                    out.push(acc as u8);
                    acc = 0;
                    nbits = 0;
                    if out.len() >= size {
                        break 'outer;
                    }
                }
            }
        }
    }
    out.truncate(size);
    // The BIOS writes its Huffman output a word at a time, so it may go straight to video
    // memory (where a single byte would land in both halves of its halfword).
    for (i, w) in out.chunks(4).enumerate() {
        let mut b = [0u8; 4];
        b[..w.len()].copy_from_slice(w);
        bus.store32(dst + i as u32 * 4, u32::from_le_bytes(b));
    }
    bus.idle(out.len() as u64);
    (stream, dst + out.len().next_multiple_of(4) as u32)
}

fn diff8(bus: &mut Bus, src: u32, dst: u32, vram: bool) -> (u32, u32) {
    let mut src = src & !3;
    let size = (bus.load32(src) >> 8) as usize;
    src += 4;
    let mut out = Vec::with_capacity(size);
    let mut v = 0u8;
    for _ in 0..size.min(0x40000) {
        v = v.wrapping_add(bus.load8(src));
        src += 1;
        out.push(v);
    }
    (src, emit(bus, dst, &out, vram))
}

fn diff16(bus: &mut Bus, src: u32, mut dst: u32) -> (u32, u32) {
    let mut src = src & !3;
    let size = (bus.load32(src) >> 8) as usize;
    src += 4;
    let mut v = 0u16;
    for _ in 0..(size / 2).min(0x20000) {
        v = v.wrapping_add(bus.load16(src));
        src += 2;
        bus.store16(dst, v);
        dst += 2;
    }
    (src, dst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::{Kind, Save};

    /// Huffman data for `bytes` with 8-bit symbols and a tree of one node: two leaves, 0x41
    /// for a 0 bit and 0x42 for a 1.
    fn ab_stream(bits: u32, n: usize) -> Vec<u8> {
        let mut d = vec![];
        d.extend_from_slice(&((n as u32) << 8 | 0x28).to_le_bytes());
        // The tree: its size ((1 + 1) * 2 bytes), the root, its two leaves.
        d.extend_from_slice(&[1, 0xC0, 0x41, 0x42]);
        d.extend_from_slice(&bits.to_le_bytes());
        d
    }

    #[test]
    fn unpacking_tells_where_it_stopped() {
        let mut bus = Bus::new(vec![0; 0x200], Save::new(Kind::None, None));
        // LZ77 of "ABCDE": the header, a flag byte (all plain), five bytes.
        let data = [0x10, 5, 0, 0, 0, b'A', b'B', b'C', b'D', b'E'];
        for (i, b) in data.iter().enumerate() {
            bus.store8(0x0200_0000 + i as u32, *b);
        }
        let (src, dst) = lz77(&mut bus, 0x0200_0000, 0x0300_0000, false);
        assert_eq!((src, dst), (0x0200_000A, 0x0300_0005));
        assert_eq!(
            (0..5)
                .map(|i| bus.load8(0x0300_0000 + i))
                .collect::<Vec<_>>(),
            b"ABCDE"
        );
    }

    #[test]
    fn huffman_goes_to_video_memory_whole() {
        let mut bus = Bus::new(vec![0; 0x200], Save::new(Kind::None, None));
        // ABBA ABAB: the bits from the top.
        let data = ab_stream(0b0110_0101 << 24, 8);
        for (i, b) in data.iter().enumerate() {
            bus.store8(0x0200_0000 + i as u32, *b);
        }
        huffman(&mut bus, 0x0200_0000, 0x0600_0000);
        let got: Vec<u8> = (0..8).map(|i| bus.load8(0x0600_0000 + i)).collect();
        assert_eq!(got, b"ABBAABAB");
    }
}
