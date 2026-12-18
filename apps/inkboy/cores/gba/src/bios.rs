//! The BIOS's software interrupts, done here in place of Nintendo's BIOS, which is not ours
//! to ship: the arithmetic, the copies, the decompressors, waiting for interrupts.

use crate::bus::Bus;
use crate::cpu::{Cpu, MODE_IRQ, MODE_SVC, MODE_SYS};

/// Do software interrupt `n` for the processor, as the BIOS would.
pub fn call(cpu: &mut Cpu, bus: &mut Bus, n: u8) {
    // A call costs about what the BIOS's way in and out does.
    bus.idle(20);
    let r = &mut cpu.r;
    match n {
        0x00 => soft_reset(cpu, bus),
        0x01 => ram_reset(bus, r[0]),
        0x02 | 0x03 => {
            bus.halted = true;
        }
        0x04 => {
            let (discard, want) = (r[0] != 0, r[1] as u16);
            intr_wait(cpu, bus, discard, want);
        }
        0x05 => {
            r[0] = 1;
            r[1] = 1;
            intr_wait(cpu, bus, true, 1);
        }
        0x06 => div(r, r[0] as i32, r[1] as i32),
        0x07 => div(r, r[1] as i32, r[0] as i32),
        0x08 => r[0] = (r[0] as f64).sqrt() as u32,
        0x09 => r[0] = arctan(r[0] as i32) as u32,
        0x0A => r[0] = arctan2(r[0] as i32, r[1] as i32) as u32 & 0xFFFF,
        0x0B => cpu_set(bus, r[0], r[1], r[2]),
        0x0C => cpu_fast_set(bus, r[0], r[1], r[2]),
        0x0D => r[0] = 0xBAAE_187F,
        0x0E => bg_affine(bus, r[0], r[1], r[2]),
        0x0F => obj_affine(bus, r[0], r[1], r[2], r[3]),
        0x10 => bit_unpack(bus, r[0], r[1], r[2]),
        0x11 => lz77(bus, r[0], r[1], false),
        0x12 => lz77(bus, r[0], r[1], true),
        0x13 => huffman(bus, r[0], r[1]),
        0x14 => run_length(bus, r[0], r[1], false),
        0x15 => run_length(bus, r[0], r[1], true),
        0x16 => diff8(bus, r[0], r[1], false),
        0x17 => diff8(bus, r[0], r[1], true),
        0x18 => diff16(bus, r[0], r[1]),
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

fn div(r: &mut [u32; 16], a: i32, b: i32) {
    if b == 0 {
        r[0] = if a < 0 { u32::MAX } else { 1 };
        r[1] = a as u32;
        r[3] = 1;
        return;
    }
    let q = a.wrapping_div(b);
    r[0] = q as u32;
    r[1] = a.wrapping_rem(b) as u32;
    r[3] = q.unsigned_abs();
}

fn arctan(x: i32) -> i32 {
    let a = -((x.wrapping_mul(x)) >> 14);
    let mut b = ((0xA9 * a) >> 14) + 0x390;
    for k in [0x91C, 0xFB6, 0x16AA, 0x2081, 0x3651, 0xA2F9] {
        b = ((b * a) >> 14) + k;
    }
    (x.wrapping_mul(b)) >> 16
}

fn arctan2(x: i32, y: i32) -> i32 {
    if y == 0 {
        return if x >= 0 { 0 } else { 0x8000 };
    }
    if x == 0 {
        return if y >= 0 { 0x4000 } else { 0xC000 };
    }
    if y >= 0 {
        if x >= 0 {
            if x >= y {
                return arctan((y << 14) / x);
            }
        } else if -x >= y {
            return arctan((y << 14) / x) + 0x8000;
        }
        0x4000 - arctan((x << 14) / y)
    } else {
        if x <= 0 {
            if -x > -y {
                return arctan((y << 14) / x) + 0x8000;
            }
        } else if x >= -y {
            return arctan((y << 14) / x) + 0x10000;
        }
        0xC000 - arctan((x << 14) / y)
    }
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
        return;
    }
    bus.waiting = true;
    // Interrupts on, halt, and come back to this same call once woken.
    bus.store8(0x0400_0208, 1);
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

fn cpu_set(bus: &mut Bus, mut src: u32, mut dst: u32, ctrl: u32) {
    let count = ctrl & 0x1F_FFFF;
    let fill = ctrl & (1 << 24) != 0;
    let word = ctrl & (1 << 26) != 0;
    if src < 0x0200_0000 {
        return;
    }
    bus.idle(count as u64 * 2);
    // The addresses go to the bus as they are: memory ignores their low bits, but the
    // save's 8-bit memory sees them, and a halfword read from an odd address is turned
    // round as the processor's own.
    if word {
        let v = bus.load32(src);
        for _ in 0..count {
            let x = if fill { v } else { bus.load32(src) };
            bus.store32(dst, x);
            dst = dst.wrapping_add(4);
            if !fill {
                src = src.wrapping_add(4);
            }
        }
    } else {
        let half = |bus: &mut Bus, at: u32| {
            let v = bus.load16(at);
            if at & 1 != 0 { v >> 8 } else { v }
        };
        let v = half(bus, src);
        for _ in 0..count {
            let x = if fill { v } else { half(bus, src) };
            bus.store16(dst, x);
            dst = dst.wrapping_add(2);
            if !fill {
                src = src.wrapping_add(2);
            }
        }
    }
}

fn cpu_fast_set(bus: &mut Bus, src: u32, dst: u32, ctrl: u32) {
    let count = (ctrl & 0x1F_FFFF).div_ceil(8) * 8;
    cpu_set(bus, src, dst, (ctrl & (1 << 24)) | (1 << 26) | count);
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
        let m = [(sx * cos) >> 14, -((sx * sin) >> 14), (sy * sin) >> 14, (sy * cos) >> 14];
        for v in m {
            bus.store16(dst, v as u16);
            dst = dst.wrapping_add(step);
        }
        src += 8;
    }
}

fn bit_unpack(bus: &mut Bus, mut src: u32, mut dst: u32, info: u32) {
    let len = bus.load16(info) as u32;
    let from = bus.load8(info + 2) as u32;
    let to = bus.load8(info + 3) as u32;
    let off = bus.load32(info + 4);
    let (offset, zero) = (off & 0x7FFF_FFFF, off >> 31 != 0);
    if from == 0 || to == 0 || 32 % to != 0 {
        return;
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
}

/// Write decompressed bytes: to video memory a halfword at a time, as the BIOS does.
fn emit(bus: &mut Bus, dst: u32, out: &[u8], vram: bool) {
    if vram {
        for (i, pair) in out.chunks(2).enumerate() {
            let v = pair[0] as u16 | (*pair.get(1).unwrap_or(&0) as u16) << 8;
            bus.store16(dst + i as u32 * 2, v);
        }
    } else {
        for (i, b) in out.iter().enumerate() {
            bus.store8(dst + i as u32, *b);
        }
    }
    bus.idle(out.len() as u64);
}

fn lz77(bus: &mut Bus, mut src: u32, dst: u32, vram: bool) {
    let size = (bus.load32(src) >> 8) as usize;
    src += 4;
    if size > 0x40000 {
        return;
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
                    let v = if disp <= out.len() { out[out.len() - disp] } else { 0 };
                    out.push(v);
                }
            }
        }
    }
    out.truncate(size);
    emit(bus, dst, &out, vram);
}

fn run_length(bus: &mut Bus, mut src: u32, dst: u32, vram: bool) {
    let size = (bus.load32(src) >> 8) as usize;
    src += 4;
    if size > 0x40000 {
        return;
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
    emit(bus, dst, &out, vram);
}

fn huffman(bus: &mut Bus, src: u32, dst: u32) {
    let header = bus.load32(src);
    let bits = header & 15;
    let size = (header >> 8) as usize;
    if !(bits == 4 || bits == 8) || size > 0x40000 {
        return;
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
}

fn diff8(bus: &mut Bus, mut src: u32, dst: u32, vram: bool) {
    let size = (bus.load32(src) >> 8) as usize;
    src += 4;
    let mut out = Vec::with_capacity(size);
    let mut v = 0u8;
    for _ in 0..size.min(0x40000) {
        v = v.wrapping_add(bus.load8(src));
        src += 1;
        out.push(v);
    }
    emit(bus, dst, &out, vram);
}

fn diff16(bus: &mut Bus, mut src: u32, mut dst: u32) {
    let size = (bus.load32(src) >> 8) as usize;
    src += 4;
    let mut v = 0u16;
    for _ in 0..(size / 2).min(0x20000) {
        v = v.wrapping_add(bus.load16(src));
        src += 2;
        bus.store16(dst, v);
        dst += 2;
    }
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
