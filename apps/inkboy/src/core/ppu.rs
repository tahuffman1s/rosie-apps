//! The picture: drawn a line at a time, at the moment the real screen would start sending
//! that line. Lines can be skipped when nobody will see the frame, which is most of them on
//! an e-ink panel.

use super::state::{Reader, StateError, Writer};

pub const W: usize = 160;
pub const H: usize = 144;
const LINE: u32 = 456;
const FRAME: u32 = LINE * 154;

pub struct Ppu {
    pub vram: Vec<u8>,
    pub oam: [u8; 0xA0],
    pub cgb: bool,
    lcdc: u8,
    stat: u8,
    scy: u8,
    scx: u8,
    lyc: u8,
    bgp: u8,
    obp: [u8; 2],
    wy: u8,
    wx: u8,
    /// Which half of video memory the program sees (colour model).
    pub vbk: u8,
    bcps: u8,
    ocps: u8,
    bg_pal: [u8; 64],
    obj_pal: [u8; 64],
    opri: u8,
    bg_rgb: [u16; 32],
    obj_rgb: [u16; 32],
    line: u8,
    dots: u32,
    mode: u8,
    next: u32,
    /// Line 153 has already begun reporting itself as line 0.
    early0: bool,
    win_line: u8,
    win_on: bool,
    stat_line: bool,
    off_dots: u32,
    /// The finished picture: 15-bit colour on the colour model, shades 0-3 otherwise.
    pub frame: Vec<u16>,
    pub frame_done: bool,
    /// Do everything but draw (the frame will not be shown).
    pub skip: bool,
}

impl Ppu {
    pub fn new(cgb: bool) -> Ppu {
        let mut p = Ppu {
            vram: vec![0; 0x4000],
            oam: [0; 0xA0],
            cgb,
            lcdc: 0x91,
            stat: 0,
            scy: 0,
            scx: 0,
            lyc: 0,
            bgp: 0xFC,
            obp: [0xFF; 2],
            wy: 0,
            wx: 0,
            vbk: 0,
            bcps: 0,
            ocps: 0,
            bg_pal: [0xFF; 64],
            obj_pal: [0xFF; 64],
            opri: 0,
            bg_rgb: [0x7FFF; 32],
            obj_rgb: [0x7FFF; 32],
            line: 0,
            dots: 0,
            mode: 2,
            next: 80,
            early0: false,
            win_line: 0,
            win_on: false,
            stat_line: false,
            off_dots: 0,
            frame: vec![0; W * H],
            frame_done: false,
            skip: false,
        };
        p.blank();
        p
    }

    fn on(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    pub fn mode(&self) -> u8 {
        self.mode
    }

    pub fn lcd_on(&self) -> bool {
        self.on()
    }

    fn blank(&mut self) {
        let white = if self.cgb { 0x7FFF } else { 0 };
        self.frame.fill(white);
    }

    fn ly(&self) -> u8 {
        if self.early0 {
            0
        } else {
            self.line
        }
    }

    fn update_stat(&mut self, iflag: &mut u8) {
        let s = self.stat;
        let line = self.on()
            && ((s & 0x40 != 0 && self.ly() == self.lyc)
                || (s & 0x20 != 0 && self.mode == 2)
                || (s & 0x10 != 0 && self.mode == 1)
                || (s & 0x08 != 0 && self.mode == 0));
        if line && !self.stat_line {
            *iflag |= 2;
        }
        self.stat_line = line;
    }

    /// Advance by `n` dots. True when a visible line just finished (the moment for a
    /// line-by-line video memory copy).
    #[inline]
    pub fn tick(&mut self, n: u32, iflag: &mut u8) -> bool {
        if !self.on() {
            self.off_dots += n;
            if self.off_dots >= FRAME {
                self.off_dots -= FRAME;
                self.frame_done = true;
            }
            return false;
        }
        self.dots += n;
        if self.dots < self.next {
            return false;
        }
        self.advance(iflag)
    }

    fn advance(&mut self, iflag: &mut u8) -> bool {
        let mut hblank = false;
        match self.mode {
            2 => {
                self.mode = 3;
                self.next = 252;
                if !self.skip {
                    self.render_line();
                } else if self.window_shows() {
                    self.win_line = self.win_line.wrapping_add(1);
                }
            }
            3 => {
                self.mode = 0;
                self.next = LINE;
                hblank = true;
            }
            0 => {
                self.dots -= LINE;
                self.line += 1;
                if self.line as usize == H {
                    self.mode = 1;
                    self.next = LINE;
                    *iflag |= 1;
                    self.frame_done = true;
                } else {
                    self.start_line();
                }
            }
            _ => {
                if self.line == 153 && !self.early0 {
                    self.early0 = true;
                    self.next = LINE;
                } else {
                    self.dots -= LINE;
                    self.line += 1;
                    if self.line == 153 {
                        self.next = 4;
                    } else if self.line == 154 {
                        self.line = 0;
                        self.early0 = false;
                        self.win_line = 0;
                        self.win_on = false;
                        self.start_line();
                    }
                }
            }
        }
        self.update_stat(iflag);
        hblank
    }

    fn start_line(&mut self) {
        self.mode = 2;
        self.next = 80;
        if self.line == self.wy {
            self.win_on = true;
        }
    }

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xFF40 => self.lcdc,
            0xFF41 => {
                let mode = if self.on() { self.mode } else { 0 };
                0x80 | self.stat & 0x78 | u8::from(self.ly() == self.lyc) << 2 | mode
            }
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => self.ly(),
            0xFF45 => self.lyc,
            0xFF47 => self.bgp,
            0xFF48 => self.obp[0],
            0xFF49 => self.obp[1],
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            0xFF4F if self.cgb => self.vbk | 0xFE,
            0xFF68 if self.cgb => self.bcps | 0x40,
            0xFF69 if self.cgb => self.bg_pal[self.bcps as usize & 63],
            0xFF6A if self.cgb => self.ocps | 0x40,
            0xFF6B if self.cgb => self.obj_pal[self.ocps as usize & 63],
            0xFF6C if self.cgb => self.opri | 0xFE,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8, iflag: &mut u8) {
        match addr {
            0xFF40 => {
                let was = self.on();
                self.lcdc = v;
                if was != self.on() {
                    self.line = 0;
                    self.dots = 0;
                    self.early0 = false;
                    self.win_line = 0;
                    self.win_on = false;
                    self.off_dots = 0;
                    if was {
                        self.mode = 0;
                        self.blank();
                    } else {
                        self.start_line();
                    }
                }
            }
            0xFF41 => self.stat = v & 0x78,
            0xFF42 => self.scy = v,
            0xFF43 => self.scx = v,
            0xFF45 => self.lyc = v,
            0xFF47 => self.bgp = v,
            0xFF48 => self.obp[0] = v,
            0xFF49 => self.obp[1] = v,
            0xFF4A => self.wy = v,
            0xFF4B => self.wx = v,
            0xFF4F if self.cgb => self.vbk = v & 1,
            0xFF68 if self.cgb => self.bcps = v & 0xBF,
            0xFF69 if self.cgb => {
                let i = self.bcps as usize & 63;
                self.bg_pal[i] = v;
                self.bg_rgb[i / 2] =
                    u16::from_le_bytes([self.bg_pal[i & !1], self.bg_pal[i | 1]]) & 0x7FFF;
                if self.bcps & 0x80 != 0 {
                    self.bcps = 0x80 | (i as u8 + 1) & 63;
                }
            }
            0xFF6A if self.cgb => self.ocps = v & 0xBF,
            0xFF6B if self.cgb => {
                let i = self.ocps as usize & 63;
                self.obj_pal[i] = v;
                self.obj_rgb[i / 2] =
                    u16::from_le_bytes([self.obj_pal[i & !1], self.obj_pal[i | 1]]) & 0x7FFF;
                if self.ocps & 0x80 != 0 {
                    self.ocps = 0x80 | (i as u8 + 1) & 63;
                }
            }
            0xFF6C if self.cgb => self.opri = v & 1,
            _ => return,
        }
        self.update_stat(iflag);
    }

    fn window_shows(&self) -> bool {
        self.win_on && self.lcdc & 0x20 != 0 && self.wx < 167 && (self.cgb || self.lcdc & 1 != 0)
    }

    /// One row of a tile map into `out` from `x` on: colour in bits 0-1, palette in 2-4,
    /// "in front of objects" in bit 7.
    fn tile_row(&self, out: &mut [u8; W], map: usize, mut sx: u8, sy: u8, mut x: usize) {
        let row = (sy as usize >> 3) * 32;
        while x < W {
            let at = map + row + (sx as usize >> 3);
            let tile = self.vram[at];
            let attr = if self.cgb { self.vram[0x2000 + at] } else { 0 };
            let ty = if attr & 0x40 != 0 {
                7 - (sy & 7)
            } else {
                sy & 7
            } as usize;
            let base = if self.lcdc & 0x10 != 0 {
                tile as usize * 16
            } else {
                (0x1000 + tile as i8 as i32 * 16) as usize
            } + if attr & 8 != 0 { 0x2000 } else { 0 }
                + ty * 2;
            let (lo, hi) = (self.vram[base], self.vram[base + 1]);
            let meta = (attr & 7) << 2 | attr & 0x80;
            let mut bit = sx & 7;
            while bit < 8 && x < W {
                let b = if attr & 0x20 != 0 { bit } else { 7 - bit };
                out[x] = (lo >> b) & 1 | ((hi >> b) & 1) << 1 | meta;
                x += 1;
                bit += 1;
            }
            sx = sx.wrapping_add(8 - (sx & 7));
        }
    }

    fn render_line(&mut self) {
        let ly = self.line;
        let lcdc = self.lcdc;
        let mut bg = [0u8; W];
        if self.cgb || lcdc & 1 != 0 {
            let map = if lcdc & 8 != 0 { 0x1C00 } else { 0x1800 };
            self.tile_row(&mut bg, map, self.scx, self.scy.wrapping_add(ly), 0);
        }
        if self.window_shows() {
            let map = if lcdc & 0x40 != 0 { 0x1C00 } else { 0x1800 };
            let left = self.wx as i32 - 7;
            let x = left.max(0) as usize;
            self.tile_row(&mut bg, map, (x as i32 - left) as u8, self.win_line, x);
            self.win_line = self.win_line.wrapping_add(1);
        }

        let out = &mut self.frame[ly as usize * W..(ly as usize + 1) * W];
        if self.cgb {
            for (o, p) in out.iter_mut().zip(bg.iter()) {
                *o = self.bg_rgb[(*p as usize >> 2 & 7) * 4 + (*p as usize & 3)];
            }
        } else {
            for (o, p) in out.iter_mut().zip(bg.iter()) {
                *o = (self.bgp >> ((*p & 3) * 2) & 3) as u16;
            }
        }
        if lcdc & 2 == 0 {
            return;
        }

        // Up to ten objects on a line, in the order they sit in memory.
        let tall = if lcdc & 4 != 0 { 16 } else { 8 };
        let mut list = [0usize; 10];
        let mut n = 0;
        for i in 0..40 {
            let top = self.oam[i * 4] as i32 - 16;
            if (top..top + tall).contains(&(ly as i32)) {
                list[n] = i;
                n += 1;
                if n == 10 {
                    break;
                }
            }
        }
        let list = &mut list[..n];
        if !self.cgb || self.opri != 0 {
            // The left-most wins; memory order settles ties (the sort is stable).
            list.sort_by_key(|i| self.oam[*i * 4 + 1]);
        }
        let mut taken = [false; W];
        for &i in list.iter() {
            let o = &self.oam[i * 4..i * 4 + 4];
            let (top, left, attr) = (o[0] as i32 - 16, o[1] as i32 - 8, o[3]);
            if left <= -8 || left >= W as i32 {
                continue;
            }
            let mut row = ly as i32 - top;
            if attr & 0x40 != 0 {
                row = tall - 1 - row;
            }
            let tile = if tall == 16 { o[2] & 0xFE } else { o[2] } as usize;
            let base =
                tile * 16 + row as usize * 2 + if self.cgb && attr & 8 != 0 { 0x2000 } else { 0 };
            let (lo, hi) = (self.vram[base], self.vram[base + 1]);
            for bit in 0..8 {
                let x = left + bit;
                if x < 0 || x >= W as i32 || taken[x as usize] {
                    continue;
                }
                let b = if attr & 0x20 != 0 { bit } else { 7 - bit };
                let c = (lo >> b) & 1 | ((hi >> b) & 1) << 1;
                if c == 0 {
                    continue;
                }
                let x = x as usize;
                taken[x] = true;
                let under = bg[x];
                let behind = if self.cgb {
                    lcdc & 1 != 0 && under & 3 != 0 && (under & 0x80 != 0 || attr & 0x80 != 0)
                } else {
                    attr & 0x80 != 0 && under & 3 != 0
                };
                if behind {
                    continue;
                }
                out[x] = if self.cgb {
                    self.obj_rgb[(attr as usize & 7) * 4 + c as usize]
                } else {
                    (self.obp[(attr as usize >> 4) & 1] >> (c * 2) & 3) as u16
                };
            }
        }
    }

    pub fn save(&self, w: &mut Writer) {
        w.bytes(&self.vram);
        w.bytes(&self.oam);
        for v in [
            self.lcdc,
            self.stat,
            self.scy,
            self.scx,
            self.lyc,
            self.bgp,
            self.obp[0],
            self.obp[1],
            self.wy,
            self.wx,
        ] {
            w.u8(v);
        }
        for v in [
            self.vbk,
            self.bcps,
            self.ocps,
            self.opri,
            self.line,
            self.mode,
            self.win_line,
        ] {
            w.u8(v);
        }
        w.bytes(&self.bg_pal);
        w.bytes(&self.obj_pal);
        w.u32(self.dots);
        w.u32(self.next);
        w.u32(self.off_dots);
        w.u8(u8::from(self.early0) | u8::from(self.win_on) << 1 | u8::from(self.stat_line) << 2);
        for p in &self.frame {
            w.u16(*p);
        }
    }

    pub fn load(&mut self, r: &mut Reader) -> Result<(), StateError> {
        r.bytes(&mut self.vram)?;
        r.bytes(&mut self.oam)?;
        self.lcdc = r.u8()?;
        self.stat = r.u8()? & 0x78;
        self.scy = r.u8()?;
        self.scx = r.u8()?;
        self.lyc = r.u8()?;
        self.bgp = r.u8()?;
        self.obp = [r.u8()?, r.u8()?];
        self.wy = r.u8()?;
        self.wx = r.u8()?;
        self.vbk = r.u8()? & 1;
        self.bcps = r.u8()? & 0xBF;
        self.ocps = r.u8()? & 0xBF;
        self.opri = r.u8()? & 1;
        self.line = r.u8()?;
        self.mode = r.u8()?;
        self.win_line = r.u8()?;
        r.bytes(&mut self.bg_pal)?;
        r.bytes(&mut self.obj_pal)?;
        self.dots = r.u32()?;
        self.next = r.u32()?;
        self.off_dots = r.u32()?;
        let bits = r.u8()?;
        self.early0 = bits & 1 != 0;
        self.win_on = bits & 2 != 0;
        self.stat_line = bits & 4 != 0;
        for p in self.frame.iter_mut() {
            *p = r.u16()? & 0x7FFF;
        }
        if self.line > 153
            || self.mode > 3
            || (self.mode == 1) != (self.line as usize >= H)
            || self.dots > 2 * LINE
            || self.next > LINE
            || self.off_dots > FRAME
        {
            return Err(StateError::Damaged);
        }
        for i in 0..32 {
            self.bg_rgb[i] =
                u16::from_le_bytes([self.bg_pal[i * 2], self.bg_pal[i * 2 + 1]]) & 0x7FFF;
            self.obj_rgb[i] =
                u16::from_le_bytes([self.obj_pal[i * 2], self.obj_pal[i * 2 + 1]]) & 0x7FFF;
        }
        Ok(())
    }
}
