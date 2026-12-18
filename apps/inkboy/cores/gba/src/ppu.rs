//! The picture: drawn a line at a time, at the start of each line's horizontal blank, from
//! video memory, the palettes, the objects and the display registers.

use crate::snap::Snap;

pub const W: usize = 240;
pub const H: usize = 160;

/// A pixel of a layer with nothing in it.
const CLEAR: u16 = 0x8000;

pub struct Ppu {
    pub vram: Vec<u8>,
    pub palette: Vec<u8>,
    pub oam: Vec<u8>,
    /// The last picture, in the console's colours (5 bits each of red, green, blue).
    pub frame: Vec<u16>,
    /// The affine backgrounds' (2 and 3) position for the line being drawn: 8 bits of
    /// fraction.
    ref_x: [i32; 2],
    ref_y: [i32; 2],
    bg: [[u16; W]; 4],
    obj: [u16; W],
    obj_prio: [u8; W],
    obj_semi: [bool; W],
    obj_win: [bool; W],
}

impl Default for Ppu {
    fn default() -> Ppu {
        Ppu::new()
    }
}

fn r16(m: &[u8], a: usize) -> u16 {
    u16::from_le_bytes([m[a], m[a + 1]])
}

/// A 28-bit signed reference point from the registers.
fn ref_point(io: &[u8], at: usize) -> i32 {
    let v = u32::from_le_bytes(io[at..at + 4].try_into().unwrap());
    ((v << 4) as i32) >> 4
}

const SIZES: [[(usize, usize); 4]; 3] = [
    [(8, 8), (16, 16), (32, 32), (64, 64)],
    [(16, 8), (32, 8), (32, 16), (64, 32)],
    [(8, 16), (8, 32), (16, 32), (32, 64)],
];

impl Ppu {
    pub fn new() -> Ppu {
        Ppu {
            vram: vec![0; 0x18000],
            palette: vec![0; 0x400],
            oam: vec![0; 0x400],
            frame: vec![0x7FFF; W * H],
            ref_x: [0; 2],
            ref_y: [0; 2],
            bg: [[CLEAR; W]; 4],
            obj: [CLEAR; W],
            obj_prio: [4; W],
            obj_semi: [false; W],
            obj_win: [false; W],
        }
    }

    /// A reference point was written: background `bg` (2 or 3) starts from it now.
    pub fn latch_ref(&mut self, io: &[u8], bg: usize) {
        let at = 0x28 + (bg - 2) * 0x10;
        self.ref_x[bg - 2] = ref_point(io, at);
        self.ref_y[bg - 2] = ref_point(io, at + 4);
    }

    /// The start of a picture: the affine backgrounds start again from their registers.
    pub fn vblank(&mut self, io: &[u8]) {
        self.latch_ref(io, 2);
        self.latch_ref(io, 3);
    }

    /// A line went by: the affine backgrounds move on by a line.
    pub fn next_line(&mut self, io: &[u8]) {
        for i in 0..2 {
            let base = 0x20 + i * 0x10;
            self.ref_x[i] += r16(io, base + 2) as i16 as i32;
            self.ref_y[i] += r16(io, base + 6) as i16 as i32;
        }
    }

    fn colour(&self, index: usize) -> u16 {
        r16(&self.palette, index * 2) & 0x7FFF
    }

    pub fn render_line(&mut self, io: &[u8], line: u32) {
        let line = line as usize;
        let dispcnt = r16(io, 0);
        let out = line * W;
        if dispcnt & 0x80 != 0 {
            self.frame[out..out + W].fill(0x7FFF);
            return;
        }
        let mode = dispcnt & 7;
        for bg in 0..4 {
            self.bg[bg].fill(CLEAR);
            if dispcnt & (0x100 << bg) == 0 {
                continue;
            }
            match (mode, bg) {
                (0, _) | (1, 0) | (1, 1) => self.text_bg(io, bg, line),
                (1, 2) | (2, 2) | (2, 3) => self.affine_bg(io, bg),
                (3, 2) | (4, 2) | (5, 2) => self.bitmap_bg(io, mode, dispcnt),
                _ => {}
            }
        }
        self.obj.fill(CLEAR);
        self.obj_prio.fill(4);
        self.obj_semi.fill(false);
        self.obj_win.fill(false);
        if dispcnt & 0x1000 != 0 {
            self.objects(io, line, dispcnt);
        }
        self.compose(io, line, dispcnt);
    }

    fn mosaic(io: &[u8]) -> (usize, usize) {
        let m = r16(io, 0x4C);
        ((m & 15) as usize + 1, ((m >> 4) & 15) as usize + 1)
    }

    fn text_bg(&mut self, io: &[u8], bg: usize, line: usize) {
        let cnt = r16(io, 0x08 + bg * 2);
        let hofs = (r16(io, 0x10 + bg * 4) & 0x1FF) as usize;
        let vofs = (r16(io, 0x12 + bg * 4) & 0x1FF) as usize;
        let chars = ((cnt >> 2) & 3) as usize * 0x4000;
        let screen = ((cnt >> 8) & 31) as usize * 0x800;
        let deep = cnt & 0x80 != 0;
        let (w, h) = match cnt >> 14 {
            0 => (256, 256),
            1 => (512, 256),
            2 => (256, 512),
            _ => (512, 512),
        };
        let (mw, mh) = if cnt & 0x40 != 0 { Ppu::mosaic(io) } else { (1, 1) };
        let line = line - line % mh;
        let py = (line + vofs) & (h - 1);
        let row_block = (py / 256) * if w == 512 { 2 } else { 1 };
        let ty = (py % 256) / 8;
        let mut x = 0;
        while x < W {
            let px = (x - x % mw + hofs) & (w - 1);
            let block = row_block + px / 256;
            let entry_at = screen + block * 0x800 + (ty * 32 + (px % 256) / 8) * 2;
            if entry_at + 1 >= self.vram.len() {
                x += 1;
                continue;
            }
            let entry = r16(&self.vram, entry_at) as usize;
            let tile = entry & 0x3FF;
            let mut fy = py % 8;
            if entry & 0x800 != 0 {
                fy = 7 - fy;
            }
            // The rest of this tile on this line.
            let start = px % 8;
            let run = (8 - start).min(W - x);
            for i in 0..run {
                let sx = start + i;
                if mw > 1 && i > 0 {
                    break;
                }
                let fx = if entry & 0x400 != 0 { 7 - sx } else { sx };
                let idx = if deep {
                    let a = chars + tile * 64 + fy * 8 + fx;
                    if a >= 0x10000 { 0 } else { self.vram[a] as usize }
                } else {
                    let a = chars + tile * 32 + fy * 4 + fx / 2;
                    let b = if a >= 0x10000 { 0 } else { self.vram[a] };
                    let n = if fx & 1 != 0 { b >> 4 } else { b & 15 } as usize;
                    if n == 0 { 0 } else { (entry >> 12) * 16 + n }
                };
                if idx != 0 {
                    let c = self.colour(idx);
                    if mw > 1 {
                        for k in x..(x + mw).min(W) {
                            self.bg[bg][k] = c;
                        }
                    } else {
                        self.bg[bg][x + i] = c;
                    }
                }
            }
            x += if mw > 1 { mw } else { run };
        }
    }

    fn affine_bg(&mut self, io: &[u8], bg: usize) {
        let cnt = r16(io, 0x08 + bg * 2);
        let i = bg - 2;
        let base = 0x20 + i * 0x10;
        let pa = r16(io, base) as i16 as i32;
        let pc = r16(io, base + 4) as i16 as i32;
        let chars = ((cnt >> 2) & 3) as usize * 0x4000;
        let screen = ((cnt >> 8) & 31) as usize * 0x800;
        let size = 128usize << (cnt >> 14);
        let wrap = cnt & 0x2000 != 0;
        let (mut x, mut y) = (self.ref_x[i], self.ref_y[i]);
        for px in 0..W {
            let (mut tx, mut ty) = (x >> 8, y >> 8);
            x += pa;
            y += pc;
            if wrap {
                tx &= size as i32 - 1;
                ty &= size as i32 - 1;
            } else if tx < 0 || ty < 0 || tx >= size as i32 || ty >= size as i32 {
                continue;
            }
            let (tx, ty) = (tx as usize, ty as usize);
            let tile = self.vram[screen + (ty / 8) * (size / 8) + tx / 8] as usize;
            let a = chars + tile * 64 + (ty % 8) * 8 + tx % 8;
            let idx = if a < 0x10000 { self.vram[a] as usize } else { 0 };
            if idx != 0 {
                self.bg[bg][px] = self.colour(idx);
            }
        }
    }

    fn bitmap_bg(&mut self, io: &[u8], mode: u16, dispcnt: u16) {
        let pa = r16(io, 0x20) as i16 as i32;
        let pc = r16(io, 0x24) as i16 as i32;
        let page = if dispcnt & 0x10 != 0 { 0xA000 } else { 0 };
        let (w, h) = if mode == 5 { (160, 128) } else { (240, 160) };
        let (mut x, mut y) = (self.ref_x[0], self.ref_y[0]);
        for px in 0..W {
            let (tx, ty) = (x >> 8, y >> 8);
            x += pa;
            y += pc;
            if tx < 0 || ty < 0 || tx >= w || ty >= h {
                continue;
            }
            let at = (ty * w + tx) as usize;
            self.bg[2][px] = match mode {
                3 => r16(&self.vram, at * 2) & 0x7FFF,
                4 => {
                    let idx = self.vram[page + at] as usize;
                    if idx == 0 {
                        continue;
                    }
                    self.colour(idx)
                }
                _ => r16(&self.vram, page + at * 2) & 0x7FFF,
            };
        }
    }

    fn objects(&mut self, io: &[u8], line: usize, dispcnt: u16) {
        let one_d = dispcnt & 0x40 != 0;
        let bitmap = dispcnt & 7 >= 3;
        let (mw, mh) = {
            let m = r16(io, 0x4C);
            (((m >> 8) & 15) as usize + 1, ((m >> 12) & 15) as usize + 1)
        };
        for n in 0..128 {
            let a0 = r16(&self.oam, n * 8) as usize;
            let a1 = r16(&self.oam, n * 8 + 2) as usize;
            let a2 = r16(&self.oam, n * 8 + 4) as usize;
            let affine = a0 & 0x100 != 0;
            if !affine && a0 & 0x200 != 0 {
                continue;
            }
            let shape = (a0 >> 14) & 3;
            if shape == 3 {
                continue;
            }
            let (w, h) = SIZES[shape][(a1 >> 14) & 3];
            let double = affine && a0 & 0x200 != 0;
            let (bw, bh) = if double { (w * 2, h * 2) } else { (w, h) };
            let y = a0 & 0xFF;
            let mut rel = (line + 256 - y) & 0xFF;
            if rel >= bh {
                continue;
            }
            let mosaic = a0 & 0x1000 != 0;
            if mosaic {
                rel -= rel % mh;
            }
            let mode = (a0 >> 10) & 3;
            if mode == 3 {
                continue;
            }
            let deep = a0 & 0x2000 != 0;
            let tile = a2 & 0x3FF;
            if bitmap && tile < 512 {
                continue;
            }
            let prio = ((a2 >> 10) & 3) as u8;
            let pal = (a2 >> 12) & 15;
            let mut x = (a1 & 0x1FF) as i32;
            if x >= 240 {
                x -= 512;
            }
            let stride = if one_d { (w / 8) * if deep { 2 } else { 1 } } else { 32 };
            let (pa, pb, pc, pd) = if affine {
                let p = ((a1 >> 9) & 31) * 32;
                (
                    r16(&self.oam, p + 6) as i16 as i32,
                    r16(&self.oam, p + 14) as i16 as i32,
                    r16(&self.oam, p + 22) as i16 as i32,
                    r16(&self.oam, p + 30) as i16 as i32,
                )
            } else {
                (0, 0, 0, 0)
            };
            for i in 0..bw {
                let sx = x + i as i32;
                if !(0..W as i32).contains(&sx) {
                    continue;
                }
                let sx = sx as usize;
                let (tx, ty) = if affine {
                    let (ix, iy) = (i as i32 - (bw / 2) as i32, rel as i32 - (bh / 2) as i32);
                    let tx = ((pa * ix + pb * iy) >> 8) + (w / 2) as i32;
                    let ty = ((pc * ix + pd * iy) >> 8) + (h / 2) as i32;
                    if tx < 0 || ty < 0 || tx >= w as i32 || ty >= h as i32 {
                        continue;
                    }
                    (tx as usize, ty as usize)
                } else {
                    let i = if mosaic { i - (i % mw) } else { i };
                    let tx = if a1 & 0x1000 != 0 { w - 1 - i } else { i };
                    let ty = if a1 & 0x2000 != 0 { h - 1 - rel } else { rel };
                    (tx, ty)
                };
                let idx = if deep {
                    let t = (tile & !1) + (ty / 8) * stride + (tx / 8) * 2;
                    let a = 0x10000 + (t & 0x3FF) * 32 + (ty % 8) * 8 + tx % 8;
                    let v = self.vram[a] as usize;
                    if v == 0 { 0 } else { 256 + v }
                } else {
                    let t = tile + (ty / 8) * stride + tx / 8;
                    let a = 0x10000 + (t & 0x3FF) * 32 + (ty % 8) * 4 + (tx % 8) / 2;
                    let b = self.vram[a];
                    let v = if tx & 1 != 0 { b >> 4 } else { b & 15 } as usize;
                    if v == 0 { 0 } else { 256 + pal * 16 + v }
                };
                if idx == 0 {
                    continue;
                }
                if mode == 2 {
                    self.obj_win[sx] = true;
                    continue;
                }
                if self.obj[sx] == CLEAR || prio < self.obj_prio[sx] {
                    self.obj[sx] = self.colour(idx);
                    self.obj_prio[sx] = prio;
                    self.obj_semi[sx] = mode == 1;
                }
            }
        }
    }

    fn compose(&mut self, io: &[u8], line: usize, dispcnt: u16) {
        let bldcnt = r16(io, 0x50);
        let alpha = r16(io, 0x52);
        let (eva, evb) = (((alpha & 31) as u32).min(16), (((alpha >> 8) & 31) as u32).min(16));
        let evy = ((r16(io, 0x54) & 31) as u32).min(16);
        let effect = (bldcnt >> 6) & 3;
        let windows = dispcnt & 0xE000 != 0;
        let inside = |h: u16, v: u16, x: usize| {
            let (x1, mut x2) = ((h >> 8) as usize, (h & 0xFF) as usize);
            let (y1, mut y2) = ((v >> 8) as usize, (v & 0xFF) as usize);
            if x2 > W || (x1 > x2 && x2 == 0) {
                x2 = W;
            }
            if y2 > H {
                y2 = H;
            }
            let in_x = if x1 <= x2 { x >= x1 && x < x2 } else { x >= x1 || x < x2 };
            let in_y = if y1 <= y2 { line >= y1 && line < y2 } else { line >= y1 || line < y2 };
            in_x && in_y
        };
        let (win0h, win1h, win0v, win1v) = (r16(io, 0x40), r16(io, 0x42), r16(io, 0x44), r16(io, 0x46));
        let (winin, winout) = (r16(io, 0x48), r16(io, 0x4A));
        let prios: [u16; 4] = std::array::from_fn(|i| r16(io, 0x08 + i * 2) & 3);
        let backdrop = self.colour(0);
        let out = line * W;
        for x in 0..W {
            let enable = if !windows {
                0x3F
            } else if dispcnt & 0x2000 != 0 && inside(win0h, win0v, x) {
                winin & 0x3F
            } else if dispcnt & 0x4000 != 0 && inside(win1h, win1v, x) {
                (winin >> 8) & 0x3F
            } else if dispcnt & 0x8000 != 0 && self.obj_win[x] {
                (winout >> 8) & 0x3F
            } else {
                winout & 0x3F
            };
            // The top two layers here: (colour, layer), layer 4 the objects, 5 the backdrop.
            let mut top = (backdrop, 5usize);
            let mut below = (backdrop, 5usize);
            let mut found = 0;
            'prio: for p in 0..4u8 {
                if enable & 0x10 != 0 && self.obj[x] != CLEAR && self.obj_prio[x] == p {
                    if found == 0 {
                        top = (self.obj[x], 4);
                    } else {
                        below = (self.obj[x], 4);
                    }
                    found += 1;
                    if found == 2 {
                        break 'prio;
                    }
                }
                for (bg, prio) in prios.iter().enumerate() {
                    if *prio as u8 != p || enable & (1 << bg) == 0 || self.bg[bg][x] == CLEAR {
                        continue;
                    }
                    if found == 0 {
                        top = (self.bg[bg][x], bg);
                    } else {
                        below = (self.bg[bg][x], bg);
                    }
                    found += 1;
                    if found == 2 {
                        break 'prio;
                    }
                }
            }
            let first = bldcnt & (1 << top.1) != 0;
            let second = bldcnt & (1 << (8 + below.1)) != 0;
            let fx = enable & 0x20 != 0;
            let semi = top.1 == 4 && self.obj_semi[x];
            let c = if fx && semi && second {
                blend(top.0, below.0, eva, evb)
            } else if fx && first {
                match effect {
                    1 if second => blend(top.0, below.0, eva, evb),
                    2 => fade(top.0, evy, true),
                    3 => fade(top.0, evy, false),
                    _ => top.0,
                }
            } else {
                top.0
            };
            self.frame[out + x] = c;
        }
    }

    pub fn snap(&mut self, s: &mut Snap) {
        s.bytes(&mut self.vram);
        s.bytes(&mut self.palette);
        s.bytes(&mut self.oam);
        for v in &mut self.ref_x {
            s.i32(v);
        }
        for v in &mut self.ref_y {
            s.i32(v);
        }
    }
}

fn channels(c: u16) -> [u32; 3] {
    [(c & 31) as u32, ((c >> 5) & 31) as u32, ((c >> 10) & 31) as u32]
}

fn join(c: [u32; 3]) -> u16 {
    (c[0] | c[1] << 5 | c[2] << 10) as u16
}

fn blend(a: u16, b: u16, eva: u32, evb: u32) -> u16 {
    let (a, b) = (channels(a), channels(b));
    join(std::array::from_fn(|i| ((a[i] * eva + b[i] * evb) >> 4).min(31)))
}

fn fade(a: u16, evy: u32, up: bool) -> u16 {
    let a = channels(a);
    join(std::array::from_fn(|i| if up { a[i] + (((31 - a[i]) * evy) >> 4) } else { a[i] - ((a[i] * evy) >> 4) }))
}
