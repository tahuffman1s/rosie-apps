//! The picture: drawn a line at a time, at the start of each line's horizontal blank, from
//! video memory, the palettes, the objects and the display registers.

use crate::snap::Snap;
use std::sync::mpsc;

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
    /// An object of this line blends (so the layer below the top one is wanted).
    any_semi: bool,
    /// The palettes as colours (see [`Ppu::set_colour`]).
    pal: [u16; 512],
    /// What each dot of the line being drawn shows, by the windows.
    win: [u8; W],
    /// Counts the changes to what a picture is drawn from (video memory, the palettes, the
    /// objects, the display registers), and what it was when each line of [`frame`]
    /// (Self::frame) was drawn: a line whose count is the same would come out the same, and
    /// is left as it is. A game standing still writes the same values again each picture,
    /// which is no change.
    version: u64,
    line_at: [u64; H],
    /// What changed since an [`Aside`] was last given it: video memory, by blocks of a
    /// KB, the palettes and the objects.
    vram_dirty: u128,
    pal_dirty: bool,
    oam_dirty: bool,
    /// Where lines are drawn when drawing is put aside (see [`Aside`]); none: here.
    aside: Option<Aside>,
    /// Only the even lines are drawn, each odd one the same as the line above.
    half: bool,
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
            any_semi: false,
            pal: [0; 512],
            win: [0x3F; W],
            version: 0,
            line_at: [u64::MAX; H],
            vram_dirty: ALL_VRAM,
            pal_dirty: true,
            oam_dirty: true,
            aside: None,
            half: false,
        }
    }

    /// See `half`.
    pub fn set_half(&mut self, on: bool) {
        if self.half != on {
            self.half = on;
            self.line_at = [u64::MAX; H];
        }
    }

    /// Draw on a thread of its own (the reader has two cores, and the second is mostly
    /// waiting for the panel), or here as a line comes.
    pub fn set_aside(&mut self, on: bool) {
        if on != self.aside.is_some() {
            self.aside = on.then(Aside::start);
            // (It starts from nothing.)
            self.vram_dirty = ALL_VRAM;
            self.pal_dirty = true;
            self.oam_dirty = true;
        }
    }

    /// Video memory was written, at index `at`.
    #[inline]
    pub fn vram_changed(&mut self, at: usize) {
        self.vram_dirty |= 1 << (at >> 10);
        self.changed();
    }

    /// The objects were written.
    #[inline]
    pub fn oam_changed(&mut self) {
        self.oam_dirty = true;
        self.changed();
    }

    /// Something a picture is drawn from changed.
    #[inline]
    pub fn changed(&mut self) {
        self.version += 1;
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

    /// A halfword of the palettes was written, at byte `at`.
    pub fn set_colour(&mut self, at: usize, v: u16) {
        if self.palette[at..at + 2] != v.to_le_bytes() {
            self.palette[at..at + 2].copy_from_slice(&v.to_le_bytes());
            self.pal[at / 2] = v & 0x7FFF;
            self.pal_dirty = true;
            self.changed();
        }
    }

    fn colour(&self, index: usize) -> u16 {
        self.pal[index & 511]
    }

    /// Line `line`, at its time: drawn, or handed to the [`Aside`] to draw; left as it is
    /// when nothing it is drawn from changed since it was last.
    pub fn render_line(&mut self, io: &[u8], line: u32) {
        let at = line as usize;
        if self.half && at & 1 == 1 {
            return;
        }
        if self.line_at[at] == self.version {
            return;
        }
        self.line_at[at] = self.version;
        if let Some(mut aside) = self.aside.take() {
            if aside.send(self, io, at) {
                self.aside = Some(aside);
                return;
            }
        }
        self.draw_line(io, at);
    }

    /// The picture is over: the lines drawn aside are put in it.
    pub fn picture_done(&mut self) {
        if let Some(aside) = &mut self.aside {
            aside.collect(&mut self.frame);
        }
        if self.half {
            for l in (1..H).step_by(2) {
                self.frame.copy_within((l - 1) * W..l * W, l * W);
            }
        }
    }

    /// Draw line `line` into [`frame`](Self::frame).
    pub fn draw_line(&mut self, io: &[u8], line: usize) {
        let dispcnt = r16(io, 0);
        let out = line * W;
        if dispcnt & 0x80 != 0 {
            self.frame[out..out + W].fill(0x7FFF);
            return;
        }
        let mode = dispcnt & 7;
        // The backgrounds this mode has, of those switched on.
        let mut drawn = [false; 4];
        for bg in 0..4 {
            if dispcnt & (0x100 << bg) == 0 {
                continue;
            }
            let kind = match (mode, bg) {
                (0, _) | (1, 0) | (1, 1) => 1,
                (1, 2) | (2, 2) | (2, 3) => 2,
                (3, 2) | (4, 2) | (5, 2) => 3,
                _ => continue,
            };
            self.bg[bg].fill(CLEAR);
            drawn[bg] = true;
            match kind {
                1 => self.text_bg(io, bg, line),
                2 => self.affine_bg(io, bg),
                _ => self.bitmap_bg(io, mode, dispcnt),
            }
        }
        self.obj.fill(CLEAR);
        self.obj_prio.fill(4);
        self.obj_semi.fill(false);
        self.obj_win.fill(false);
        self.any_semi = false;
        if dispcnt & 0x1000 != 0 {
            self.objects(io, line, dispcnt);
        }
        self.compose(io, line, dispcnt, drawn);
    }

    fn mosaic(io: &[u8]) -> (usize, usize) {
        let m = r16(io, 0x4C);
        ((m & 15) as usize + 1, ((m >> 4) & 15) as usize + 1)
    }

    /// A tile background's line. Without mosaic, a tile's row at a time.
    fn text_bg(&mut self, io: &[u8], bg: usize, line: usize) {
        let cnt = r16(io, 0x08 + bg * 2);
        if cnt & 0x40 != 0 && Ppu::mosaic(io) != (1, 1) {
            return self.text_bg_mosaic(io, bg, line);
        }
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
        let py = (line + vofs) & (h - 1);
        let row_block = (py / 256) * if w == 512 { 2 } else { 1 };
        let row_at = screen + row_block * 0x800 + ((py % 256) / 8) * 64;
        let Ppu {
            vram,
            pal,
            bg: lines,
            ..
        } = self;
        let out = &mut lines[bg];
        let mut x = 0;
        while x < W {
            let px = (x + hofs) & (w - 1);
            // The rest of this tile on this line.
            let start = px % 8;
            let run = (8 - start).min(W - x);
            let entry_at = row_at + (px / 256) * 0x800 + ((px % 256) / 8) * 2;
            let dots = &mut out[x..x + run];
            x += run;
            let Some(e) = vram.get(entry_at..entry_at + 2) else {
                continue;
            };
            let entry = u16::from_le_bytes([e[0], e[1]]) as usize;
            let tile = entry & 0x3FF;
            let fy = if entry & 0x800 != 0 {
                7 - py % 8
            } else {
                py % 8
            };
            // Flipped, the row is read from its other end.
            let flip = if entry & 0x400 != 0 { 7 } else { 0 };
            if deep {
                let a = chars + tile * 64 + fy * 8;
                if a >= 0x10000 {
                    continue;
                }
                let row = &vram[a..a + 8];
                for (i, d) in dots.iter_mut().enumerate() {
                    let idx = row[(start + i) ^ flip] as usize;
                    if idx != 0 {
                        *d = pal[idx];
                    }
                }
            } else {
                let a = chars + tile * 32 + fy * 4;
                if a >= 0x10000 {
                    continue;
                }
                let row = u32::from_le_bytes([vram[a], vram[a + 1], vram[a + 2], vram[a + 3]]);
                if row == 0 {
                    continue;
                }
                let colours = &pal[(entry >> 12) * 16..][..16];
                for (i, d) in dots.iter_mut().enumerate() {
                    let n = (row >> (((start + i) ^ flip) * 4)) & 15;
                    if n != 0 {
                        *d = colours[n as usize];
                    }
                }
            }
        }
    }

    fn text_bg_mosaic(&mut self, io: &[u8], bg: usize, line: usize) {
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
        let (mw, mh) = if cnt & 0x40 != 0 {
            Ppu::mosaic(io)
        } else {
            (1, 1)
        };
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
                    if a >= 0x10000 {
                        0
                    } else {
                        self.vram[a] as usize
                    }
                } else {
                    let a = chars + tile * 32 + fy * 4 + fx / 2;
                    let b = if a >= 0x10000 { 0 } else { self.vram[a] };
                    let n = if fx & 1 != 0 { b >> 4 } else { b & 15 } as usize;
                    if n == 0 {
                        0
                    } else {
                        (entry >> 12) * 16 + n
                    }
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

    /// An affine background's line. Most are neither turned nor scaled on the line (the
    /// step across is one dot, and none down): those go a tile at a time.
    fn affine_bg(&mut self, io: &[u8], bg: usize) {
        let i = bg - 2;
        let base = 0x20 + i * 0x10;
        if r16(io, base) != 0x100 || r16(io, base + 4) != 0 {
            return self.affine_any(io, bg);
        }
        let cnt = r16(io, 0x08 + bg * 2);
        let chars = ((cnt >> 2) & 3) as usize * 0x4000;
        let screen = ((cnt >> 8) & 31) as usize * 0x800;
        let size = 128i32 << (cnt >> 14);
        let (tx0, ty) = (self.ref_x[i] >> 8, self.ref_y[i] >> 8);
        let (from, to) = if cnt & 0x2000 != 0 {
            (0, W)
        } else if ty < 0 || ty >= size {
            return;
        } else {
            (
                (-tx0).clamp(0, W as i32) as usize,
                (size - tx0).clamp(0, W as i32) as usize,
            )
        };
        let ty = (ty & (size - 1)) as usize;
        let row = screen + (ty / 8) * (size as usize / 8);
        let fine = (ty % 8) * 8;
        let (mut tile, mut cell) = (usize::MAX, 0);
        for px in from..to {
            let tx = ((tx0 + px as i32) & (size - 1)) as usize;
            if tx / 8 != tile {
                tile = tx / 8;
                cell = chars + self.vram[row + tile] as usize * 64 + fine;
            }
            let a = cell + tx % 8;
            let idx = if a < 0x10000 {
                self.vram[a] as usize
            } else {
                0
            };
            if idx != 0 {
                self.bg[bg][px] = self.pal[idx];
            }
        }
    }

    /// A bitmap's line: most are neither turned nor scaled, and go straight across.
    fn bitmap_bg(&mut self, io: &[u8], mode: u16, dispcnt: u16) {
        if r16(io, 0x20) != 0x100 || r16(io, 0x24) != 0 {
            return self.bitmap_any(io, mode, dispcnt);
        }
        let page = if dispcnt & 0x10 != 0 { 0xA000 } else { 0 };
        let (w, h) = if mode == 5 { (160, 128) } else { (240, 160) };
        let (tx0, ty) = (self.ref_x[0] >> 8, self.ref_y[0] >> 8);
        if ty < 0 || ty >= h {
            return;
        }
        let (from, to) = (
            (-tx0).clamp(0, W as i32) as usize,
            (w - tx0).clamp(0, W as i32) as usize,
        );
        if from >= to {
            return;
        }
        // Where the line's first dot drawn is in the bitmap.
        let at = (ty * w + tx0 + from as i32) as usize;
        let out = &mut self.bg[2][from..to];
        match mode {
            4 => {
                for (o, &idx) in out.iter_mut().zip(&self.vram[page + at..]) {
                    if idx != 0 {
                        *o = self.pal[idx as usize];
                    }
                }
            }
            _ => {
                let from = if mode == 3 { 0 } else { page } + at * 2;
                for (o, c) in out.iter_mut().zip(self.vram[from..].chunks_exact(2)) {
                    *o = u16::from_le_bytes([c[0], c[1]]) & 0x7FFF;
                }
            }
        }
    }

    /// An affine background's line, turned or scaled any way.
    fn affine_any(&mut self, io: &[u8], bg: usize) {
        let cnt = r16(io, 0x08 + bg * 2);
        let i = bg - 2;
        let base = 0x20 + i * 0x10;
        let pa = r16(io, base) as i16 as i32;
        let pc = r16(io, base + 4) as i16 as i32;
        let chars = ((cnt >> 2) & 3) as usize * 0x4000;
        let screen = ((cnt >> 8) & 31) as usize * 0x800;
        let bits = 7 + (cnt >> 14) as u32;
        let size = 1u32 << bits;
        let wrap = cnt & 0x2000 != 0;
        let (mut x, mut y) = (self.ref_x[i], self.ref_y[i]);
        let Ppu {
            vram,
            pal,
            bg: lines,
            ..
        } = self;
        let map = &vram[screen..screen + (1 << (2 * (bits - 3)))];
        let tiles = &vram[chars..chars + 0x4000];
        let out = &mut lines[bg];
        let mut px = 0;
        if !wrap {
            // A line crosses the map once: the dots before it are passed by, and
            // the line is done at the first dot after it.
            while px < W && ((x >> 8) as u32 >= size || (y >> 8) as u32 >= size) {
                x += pa;
                y += pc;
                px += 1;
            }
        }
        let mask = size - 1;
        while px < W {
            let (tx, ty) = ((x >> 8) as u32, (y >> 8) as u32);
            if !wrap && (tx >= size || ty >= size) {
                break;
            }
            let (tx, ty) = ((tx & mask) as usize, (ty & mask) as usize);
            x += pa;
            y += pc;
            let tile = map[((ty >> 3) << (bits - 3)) + (tx >> 3)] as usize;
            let idx = tiles[tile * 64 + (ty & 7) * 8 + (tx & 7)] as usize;
            if idx != 0 {
                out[px] = pal[idx];
            }
            px += 1;
        }
    }

    /// A bitmap's line, turned or scaled any way.
    fn bitmap_any(&mut self, io: &[u8], mode: u16, dispcnt: u16) {
        let pa = r16(io, 0x20) as i16 as i32;
        let pc = r16(io, 0x24) as i16 as i32;
        let page = if dispcnt & 0x10 != 0 { 0xA000 } else { 0 };
        let (w, h) = if mode == 5 {
            (160u32, 128u32)
        } else {
            (240, 160)
        };
        let (mut x, mut y) = (self.ref_x[0], self.ref_y[0]);
        let Ppu {
            vram,
            pal,
            bg: lines,
            ..
        } = self;
        let out = &mut lines[2];
        let mut px = 0;
        // As an affine line: the dots before the picture passed by, done after it.
        while px < W && ((x >> 8) as u32 >= w || (y >> 8) as u32 >= h) {
            x += pa;
            y += pc;
            px += 1;
        }
        let (w, h) = (w as usize, h as usize);
        while px < W {
            let (tx, ty) = ((x >> 8) as u32 as usize, (y >> 8) as u32 as usize);
            if tx >= w || ty >= h {
                break;
            }
            x += pa;
            y += pc;
            let at = ty * w + tx;
            match mode {
                3 => out[px] = r16(vram, at * 2) & 0x7FFF,
                4 => {
                    let idx = vram[page + at] as usize;
                    if idx != 0 {
                        out[px] = pal[idx];
                    }
                }
                _ => out[px] = r16(vram, page + at * 2) & 0x7FFF,
            }
            px += 1;
        }
    }

    /// An affine line a dot at a time, for the tests to hold the quick way to.
    #[cfg(test)]
    fn affine_plain(&mut self, io: &[u8], bg: usize) {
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
            let idx = if a < 0x10000 {
                self.vram[a] as usize
            } else {
                0
            };
            if idx != 0 {
                self.bg[bg][px] = self.colour(idx);
            }
        }
    }

    /// A bitmap's line a dot at a time, for the tests to hold the quick way to.
    #[cfg(test)]
    fn bitmap_plain(&mut self, io: &[u8], mode: u16, dispcnt: u16) {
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
            let stride = if one_d {
                (w / 8) * if deep { 2 } else { 1 }
            } else {
                32
            };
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
            // The part of it on the screen.
            let from = (-x).max(0) as usize;
            let to = bw.min((W as i32 - x).max(0) as usize);
            if from >= to {
                continue;
            }
            let colours = if deep { 256 } else { 256 + pal * 16 };
            let Ppu {
                vram,
                pal: palette,
                obj,
                obj_prio,
                obj_semi,
                obj_win,
                any_semi,
                ..
            } = self;
            // A dot of it, of colour `idx` of its palette, at `sx` on the screen.
            let mut put = |sx: usize, idx: usize| {
                if idx == 0 {
                } else if mode == 2 {
                    obj_win[sx] = true;
                } else if obj[sx] == CLEAR || prio < obj_prio[sx] {
                    obj[sx] = palette[colours + idx];
                    obj_prio[sx] = prio;
                    obj_semi[sx] = mode == 1;
                    *any_semi |= mode == 1;
                }
            };
            if affine {
                for i in from..to {
                    let (ix, iy) = (i as i32 - (bw / 2) as i32, rel as i32 - (bh / 2) as i32);
                    let tx = ((pa * ix + pb * iy) >> 8) + (w / 2) as i32;
                    let ty = ((pc * ix + pd * iy) >> 8) + (h / 2) as i32;
                    if tx < 0 || ty < 0 || tx >= w as i32 || ty >= h as i32 {
                        continue;
                    }
                    let (tx, ty) = (tx as usize, ty as usize);
                    let idx = if deep {
                        let t = (tile & !1) + (ty / 8) * stride + (tx / 8) * 2;
                        vram[0x10000 + (t & 0x3FF) * 32 + (ty % 8) * 8 + tx % 8] as usize
                    } else {
                        let t = tile + (ty / 8) * stride + tx / 8;
                        let b = vram[0x10000 + (t & 0x3FF) * 32 + (ty % 8) * 4 + (tx % 8) / 2];
                        (if tx & 1 != 0 { b >> 4 } else { b & 15 }) as usize
                    };
                    put((x + i as i32) as usize, idx);
                }
                continue;
            }
            // Not turned: a row of its tiles, read a tile at a time (its dots 4 bits each,
            // or 8). Flipped, the row is read from its other end (its sizes are powers
            // of two).
            let ty = if a1 & 0x2000 != 0 { h - 1 - rel } else { rel };
            let flip = if a1 & 0x1000 != 0 { w - 1 } else { 0 };
            let (first, across, row_in, bits) = if deep {
                ((tile & !1) + (ty / 8) * stride, 2, (ty % 8) * 8, 8)
            } else {
                (tile + (ty / 8) * stride, 1, (ty % 8) * 4, 4)
            };
            let mut have = (usize::MAX, 0u64);
            for i in from..to {
                let tx = (if mosaic { i - (i % mw) } else { i }) ^ flip;
                if have.0 != tx / 8 {
                    let a = 0x10000 + ((first + (tx / 8) * across) & 0x3FF) * 32 + row_in;
                    let dots = if deep {
                        u64::from_le_bytes(vram[a..a + 8].try_into().unwrap())
                    } else {
                        u32::from_le_bytes(vram[a..a + 4].try_into().unwrap()) as u64
                    };
                    have = (tx / 8, dots);
                }
                let idx = (have.1 >> ((tx % 8) * bits)) as usize & ((1 << bits) - 1);
                put((x + i as i32) as usize, idx);
            }
        }
    }

    /// What each dot of `line` shows, by the windows: bits 0 to 3 the backgrounds, 4 the
    /// objects, 5 the blends.
    fn windows(&mut self, io: &[u8], line: usize, dispcnt: u16) {
        let (winin, winout) = (r16(io, 0x48), r16(io, 0x4A));
        self.win.fill((winout & 0x3F) as u8);
        if dispcnt & 0x8000 != 0 {
            let inside = ((winout >> 8) & 0x3F) as u8;
            for (w, o) in self.win.iter_mut().zip(&self.obj_win) {
                if *o {
                    *w = inside;
                }
            }
        }
        // Window 0 goes over window 1.
        for n in [1, 0] {
            if dispcnt & (0x2000 << n) == 0 {
                continue;
            }
            let (h, v) = (r16(io, 0x40 + n * 2), r16(io, 0x44 + n * 2));
            let (x1, mut x2) = ((h >> 8) as usize, (h & 0xFF) as usize);
            let (y1, mut y2) = ((v >> 8) as usize, (v & 0xFF) as usize);
            if x2 > W || (x1 > x2 && x2 == 0) {
                x2 = W;
            }
            if y2 > H {
                y2 = H;
            }
            let in_y = if y1 <= y2 {
                line >= y1 && line < y2
            } else {
                line >= y1 || line < y2
            };
            if !in_y {
                continue;
            }
            let inside = ((winin >> (n * 8)) & 0x3F) as u8;
            if x1 <= x2 {
                self.win[x1.min(W)..x2].fill(inside);
            } else {
                self.win[x1.min(W)..].fill(inside);
                self.win[..x2].fill(inside);
            }
        }
    }

    /// The line put together from its layers: `drawn` the backgrounds it has.
    fn compose(&mut self, io: &[u8], line: usize, dispcnt: u16, drawn: [bool; 4]) {
        let bldcnt = r16(io, 0x50);
        let alpha = r16(io, 0x52);
        let (eva, evb) = (
            ((alpha & 31) as u32).min(16),
            (((alpha >> 8) & 31) as u32).min(16),
        );
        let evy = ((r16(io, 0x54) & 31) as u32).min(16);
        let effect = (bldcnt >> 6) & 3;
        let windows = dispcnt & 0xE000 != 0;
        if windows {
            self.windows(io, line, dispcnt);
        }
        // The backgrounds from the front: by priority, then by number.
        let mut order = [(0usize, 0u8); 4];
        let mut n = 0;
        for p in 0..4u8 {
            for bg in 0..4 {
                if drawn[bg] && (r16(io, 0x08 + bg * 2) & 3) as u8 == p {
                    order[n] = (bg, p);
                    n += 1;
                }
            }
        }
        let order = &order[..n];
        let backdrop = self.pal[0];
        let out = line * W;
        // The layer under the top one only matters to a blend.
        let blends = effect == 1 || self.any_semi;
        let Ppu {
            frame,
            bg,
            obj,
            obj_prio,
            obj_semi,
            win,
            ..
        } = self;
        let frame = &mut frame[out..out + W];
        for x in 0..W {
            let enable = if windows { win[x] } else { 0x3F };
            // The top two layers here: (colour, layer), layer 4 the objects, 5 the backdrop.
            let mut top = (backdrop, 5usize);
            let mut below = (backdrop, 5usize);
            let most = if blends && enable & 0x20 != 0 { 2 } else { 1 };
            let mut found = 0;
            // An object is in front of the backgrounds of its priority.
            let mut object = enable & 0x10 != 0 && obj[x] != CLEAR;
            'layers: {
                for &(b, p) in order {
                    if object && obj_prio[x] <= p {
                        object = false;
                        if found == 0 {
                            top = (obj[x], 4);
                        } else {
                            below = (obj[x], 4);
                        }
                        found += 1;
                        if found == most {
                            break 'layers;
                        }
                    }
                    let c = bg[b][x];
                    if c == CLEAR || enable & (1 << b) == 0 {
                        continue;
                    }
                    if found == 0 {
                        top = (c, b);
                    } else {
                        below = (c, b);
                    }
                    found += 1;
                    if found == most {
                        break 'layers;
                    }
                }
                if object {
                    if found == 0 {
                        top = (obj[x], 4);
                    } else {
                        below = (obj[x], 4);
                    }
                }
            }
            let fx = enable & 0x20 != 0;
            let c = if !fx {
                top.0
            } else {
                let first = bldcnt & (1 << top.1) != 0;
                let second = bldcnt & (1 << (8 + below.1)) != 0;
                let semi = top.1 == 4 && obj_semi[x];
                if semi && second {
                    blend(top.0, below.0, eva, evb)
                } else if first {
                    match effect {
                        1 if second => blend(top.0, below.0, eva, evb),
                        2 => fade(top.0, evy, true),
                        3 => fade(top.0, evy, false),
                        _ => top.0,
                    }
                } else {
                    top.0
                }
            };
            frame[x] = c;
        }
    }

    pub fn snap(&mut self, s: &mut Snap) {
        s.bytes(&mut self.vram);
        self.vram_dirty = ALL_VRAM;
        self.pal_dirty = true;
        self.oam_dirty = true;
        self.changed();
        s.bytes(&mut self.palette);
        for (c, b) in self.pal.iter_mut().zip(self.palette.chunks_exact(2)) {
            *c = u16::from_le_bytes([b[0], b[1]]) & 0x7FFF;
        }
        s.bytes(&mut self.oam);
        for v in &mut self.ref_x {
            s.i32(v);
        }
        for v in &mut self.ref_y {
            s.i32(v);
        }
    }
}

/// Every block of a KB of video memory (there are 96).
const ALL_VRAM: u128 = (1 << 96) - 1;

/// The display's registers, as a line is drawn from them.
const IO_DRAWN: usize = 0x56;

/// A line to draw, as it stood when it came: the display's registers, where the affine
/// backgrounds are, and what changed in video memory, the palettes and the objects since
/// the line handed over before it.
struct Line {
    at: u8,
    io: [u8; IO_DRAWN],
    ref_x: [i32; 2],
    ref_y: [i32; 2],
    vram: Vec<(u8, Box<[u8; 1024]>)>,
    palette: Option<Box<[u8; 0x400]>>,
    oam: Option<Box<[u8; 0x400]>>,
}

enum ToAside {
    Line(Box<Line>),
    /// The picture is over: the lines drawn, back.
    Done,
}

/// Drawing on a thread of its own: each line is handed to it as it comes, with what
/// changed in what it is drawn from, and drawn there while the game runs on; at the end of
/// the picture the lines are put in it. The thread keeps its own video memory, palettes
/// and objects, brought up to date by each line before it is drawn: every change reaches
/// it, in order.
struct Aside {
    tx: mpsc::Sender<ToAside>,
    rx: mpsc::Receiver<Vec<(u8, Box<[u16; W]>)>>,
    /// Lines handed over in this picture.
    sent: usize,
}

impl Aside {
    fn start() -> Aside {
        let (tx, jobs) = mpsc::channel::<ToAside>();
        let (done, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("inkboy-gba-draw".into())
            .spawn(move || {
                let mut p = Ppu::new();
                let mut lines: Vec<(u8, Box<[u16; W]>)> = Vec::new();
                for job in jobs {
                    match job {
                        ToAside::Line(l) => {
                            for (block, data) in &l.vram {
                                let at = *block as usize * 1024;
                                p.vram[at..at + 1024].copy_from_slice(&data[..]);
                            }
                            if let Some(pal) = &l.palette {
                                p.palette.copy_from_slice(&pal[..]);
                                for (c, b) in p.pal.iter_mut().zip(p.palette.chunks_exact(2)) {
                                    *c = u16::from_le_bytes([b[0], b[1]]) & 0x7FFF;
                                }
                            }
                            if let Some(oam) = &l.oam {
                                p.oam.copy_from_slice(&oam[..]);
                            }
                            p.ref_x = l.ref_x;
                            p.ref_y = l.ref_y;
                            let at = l.at as usize;
                            p.draw_line(&l.io, at);
                            let mut out = Box::new([0u16; W]);
                            out.copy_from_slice(&p.frame[at * W..at * W + W]);
                            lines.push((l.at, out));
                        }
                        ToAside::Done => {
                            if done.send(std::mem::take(&mut lines)).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .expect("a thread to draw on");
        Aside { tx, rx, sent: 0 }
    }

    /// Hand line `at` over, with what changed since the last; false when it is to be drawn
    /// here (the thread is gone).
    fn send(&mut self, p: &mut Ppu, io: &[u8], at: usize) -> bool {
        let mut vram = Vec::new();
        let mut dirty = std::mem::take(&mut p.vram_dirty);
        while dirty != 0 {
            let block = dirty.trailing_zeros() as usize;
            dirty &= dirty - 1;
            let mut data = Box::new([0u8; 1024]);
            data.copy_from_slice(&p.vram[block * 1024..block * 1024 + 1024]);
            vram.push((block as u8, data));
        }
        let whole = |m: &[u8]| {
            let mut b = Box::new([0u8; 0x400]);
            b.copy_from_slice(m);
            b
        };
        let palette = std::mem::take(&mut p.pal_dirty).then(|| whole(&p.palette));
        let oam = std::mem::take(&mut p.oam_dirty).then(|| whole(&p.oam));
        let mut regs = [0; IO_DRAWN];
        regs.copy_from_slice(&io[..IO_DRAWN]);
        let line = Line {
            at: at as u8,
            io: regs,
            ref_x: p.ref_x,
            ref_y: p.ref_y,
            vram,
            palette,
            oam,
        };
        if self.tx.send(ToAside::Line(Box::new(line))).is_err() {
            // (What it was to be given is lost with it: drawn here from now on.)
            return false;
        }
        self.sent += 1;
        true
    }

    /// The lines drawn aside in this picture, into `frame`.
    fn collect(&mut self, frame: &mut [u16]) {
        if std::mem::take(&mut self.sent) == 0 {
            return;
        }
        if self.tx.send(ToAside::Done).is_err() {
            return;
        }
        if let Ok(lines) = self.rx.recv() {
            for (at, px) in lines {
                let at = at as usize * W;
                frame[at..at + W].copy_from_slice(&*px);
            }
        }
    }
}

fn channels(c: u16) -> [u32; 3] {
    [
        (c & 31) as u32,
        ((c >> 5) & 31) as u32,
        ((c >> 10) & 31) as u32,
    ]
}

fn join(c: [u32; 3]) -> u16 {
    (c[0] | c[1] << 5 | c[2] << 10) as u16
}

fn blend(a: u16, b: u16, eva: u32, evb: u32) -> u16 {
    let (a, b) = (channels(a), channels(b));
    join(std::array::from_fn(|i| {
        ((a[i] * eva + b[i] * evb) >> 4).min(31)
    }))
}

fn fade(a: u16, evy: u32, up: bool) -> u16 {
    let a = channels(a);
    join(std::array::from_fn(|i| {
        if up {
            a[i] + (((31 - a[i]) * evy) >> 4)
        } else {
            a[i] - ((a[i] * evy) >> 4)
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines that go straight across are the ones the way for any line draws.
    #[test]
    fn a_line_straight_across_is_the_same_line() {
        let mut seed = 12345u64;
        let mut rnd = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as u32
        };
        let mut p = Ppu::new();
        for b in p.vram.iter_mut() {
            *b = rnd() as u8;
        }
        for c in p.pal.iter_mut() {
            *c = rnd() as u16 & 0x7FFF;
        }
        let mut io = vec![0u8; 0x400];
        for round in 0..20000 {
            // Sparse tiles now and then, so some dots are see-through.
            if round % 500 == 0 {
                for b in p.vram.iter_mut() {
                    *b = if rnd() % 3 == 0 { 0 } else { rnd() as u8 };
                }
            }
            for bg in 2..4 {
                io[0x08 + bg * 2..0x0A + bg * 2].copy_from_slice(&(rnd() as u16).to_le_bytes());
                let base = 0x20 + (bg - 2) * 0x10;
                io[base..base + 2].copy_from_slice(&0x100u16.to_le_bytes());
                io[base + 4..base + 6].copy_from_slice(&0u16.to_le_bytes());
            }
            for i in 0..2 {
                // Around the edges of the biggest map, and well outside.
                let near = |r: u32| (r % 0x60000) as i32 - 0x10000 + (r >> 20) as i32 % 256;
                p.ref_x[i] = if rnd() % 8 == 0 {
                    rnd() as i32 >> 4
                } else {
                    near(rnd())
                };
                p.ref_y[i] = if rnd() % 8 == 0 {
                    rnd() as i32 >> 4
                } else {
                    near(rnd())
                };
            }
            let dispcnt = rnd() as u16;
            for bg in 2..4 {
                p.bg[bg].fill(CLEAR);
                p.affine_plain(&io, bg);
                let any = p.bg[bg];
                p.bg[bg].fill(CLEAR);
                p.affine_bg(&io, bg);
                assert!(any == p.bg[bg], "affine {bg} round {round}");
            }
            for mode in 3..6 {
                p.bg[2].fill(CLEAR);
                p.bitmap_plain(&io, mode, dispcnt);
                let any = p.bg[2];
                p.bg[2].fill(CLEAR);
                p.bitmap_bg(&io, mode, dispcnt);
                assert!(any == p.bg[2], "bitmap {mode} round {round}");
            }
        }
    }
    /// The quick way for a turned or scaled line draws what a dot at a time does.
    #[test]
    fn a_turned_line_is_the_same_line() {
        let mut seed = 777u64;
        let mut rnd = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as u32
        };
        let mut p = Ppu::new();
        for b in p.vram.iter_mut() {
            *b = if rnd() % 4 == 0 { 0 } else { rnd() as u8 };
        }
        for c in p.pal.iter_mut() {
            *c = rnd() as u16 & 0x7FFF;
        }
        let mut io = vec![0u8; 0x400];
        let (mut quick, mut plain) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        for round in 0..20000 {
            for bg in 2..4 {
                io[0x08 + bg * 2..0x0A + bg * 2].copy_from_slice(&(rnd() as u16).to_le_bytes());
                let base = 0x20 + (bg - 2) * 0x10;
                // Mostly gentle slopes, as games turn floors; now and then anything.
                let slope = |r: u32| {
                    if r % 8 == 0 {
                        (r >> 8) as u16
                    } else {
                        ((r >> 8) % 0x400) as u16 ^ if r & 16 != 0 { 0xFFFF } else { 0 }
                    }
                };
                io[base..base + 2].copy_from_slice(&slope(rnd()).to_le_bytes());
                io[base + 4..base + 6].copy_from_slice(&slope(rnd()).to_le_bytes());
            }
            for i in 0..2 {
                let near = |r: u32| (r % 0x60000) as i32 - 0x10000 + (r >> 20) as i32 % 256;
                p.ref_x[i] = if rnd() % 8 == 0 {
                    rnd() as i32 >> 4
                } else {
                    near(rnd())
                };
                p.ref_y[i] = if rnd() % 8 == 0 {
                    rnd() as i32 >> 4
                } else {
                    near(rnd())
                };
            }
            let dispcnt = rnd() as u16;
            for bg in 2..4 {
                p.bg[bg].fill(CLEAR);
                let t = std::time::Instant::now();
                p.affine_plain(&io, bg);
                plain += t.elapsed();
                let any = p.bg[bg];
                p.bg[bg].fill(CLEAR);
                let t = std::time::Instant::now();
                p.affine_any(&io, bg);
                quick += t.elapsed();
                assert!(any == p.bg[bg], "affine {bg} round {round}");
            }
            for mode in 3..6 {
                p.bg[2].fill(CLEAR);
                let t = std::time::Instant::now();
                p.bitmap_plain(&io, mode, dispcnt);
                plain += t.elapsed();
                let any = p.bg[2];
                p.bg[2].fill(CLEAR);
                let t = std::time::Instant::now();
                p.bitmap_any(&io, mode, dispcnt);
                quick += t.elapsed();
                assert!(any == p.bg[2], "bitmap {mode} round {round}");
            }
        }
        if std::env::var_os("INKBOY_PICTURE_TIME").is_some() {
            eprintln!("turned lines: a dot at a time {plain:?}, the quick way {quick:?}");
        }
    }
}
