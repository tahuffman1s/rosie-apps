//! The picture: drawn a line at a time, at the moment the real screen would start sending
//! that line. Lines can be skipped when nobody will see the frame, which is most of them on
//! an e-ink panel.

use super::state::{Reader, StateError, Writer};
use pipeline::Pipe;

#[path = "pipeline.rs"]
mod pipeline;

pub const W: usize = 160;
pub const H: usize = 144;
const LINE: u32 = 456;
const FRAME: u32 = LINE * 154;

/// Where a line stands: what it is waiting for next.
const AT_2: u8 = 0;
const AT_80: u8 = 1;
const AT_84: u8 = 2;
const AT_HBLANK: u8 = 3;
const AT_HBLANK_2: u8 = 4;
const AT_END: u8 = 5;
const V_AT_2: u8 = 6;
const V_AT_8: u8 = 7;
const V_AT_12: u8 = 8;

/// How many dots ahead a halted processor notices an interrupt (it then takes a cycle to
/// wake up).
const HALT_AHEAD: u32 = 2;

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
    /// The line being sent, 0 to 153, and how far into its 456 dots. The line number
    /// changes at dot 0; what the program can see of a line follows a little later.
    line: u8,
    dots: u32,
    /// The dot of the next change, and which one it is.
    next: u32,
    phase: u8,
    /// What the LY register reads (line 153 reads 0 for most of its length).
    ly: u8,
    /// The line number LYC is being compared with, or -1 in the moments it is with none.
    cmp: i16,
    lyc_flag: bool,
    /// The mode as STAT reads it.
    mode: u8,
    /// The dot from which this line reads as drawn (mode 0): later with scrolling, the
    /// window and objects, and by two dots on the first line after the screen is switched
    /// on. The interrupt for it comes a dot later.
    hblank_at: u32,
    /// The three passing causes of a STAT interrupt besides the line compare.
    in_hblank: bool,
    oam_pulse: bool,
    /// The program cannot read or write object or video memory now. The four do not
    /// start together.
    pub oam_rlock: bool,
    pub oam_wlock: bool,
    pub vram_rlock: bool,
    pub vram_wlock: bool,
    /// The first line after the screen is switched on has no object search.
    first_line: bool,
    /// The first picture after the screen is switched on is not shown: it stays white.
    first_frame: bool,
    win_line: u8,
    win_on: bool,
    /// The window's line was reached with the window switched on (some of the
    /// circuit's quirks ask for this).
    wy_hit: bool,
    stat_line: bool,
    off_dots: u32,
    /// The finished picture: 15-bit colour on the colour model, shades 0-3 otherwise.
    pub frame: Vec<u16>,
    pub frame_done: bool,
    /// Do everything but draw (the frame will not be shown).
    pub skip: bool,
    /// The dot-by-dot drawing of the line in hand, once a write in the middle of it has
    /// called for that.
    pipe: Pipe,
    /// Draw every line dot by dot (slow; tests compare the two ways of drawing).
    pub exact: bool,
    /// The processor runs at twice the speed (the bus says so); a write then lands on
    /// the picture a little differently.
    pub fast: bool,
}

impl Ppu {
    /// The picture as the boot program leaves it: near the end of the last line on the
    /// first model, at the start of the blank lines on the colour one.
    pub fn new(cgb: bool) -> Ppu {
        let (line, dots) = if cgb { (144, 8) } else { (153, 396) };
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
            line,
            dots,
            next: LINE,
            phase: AT_END,
            ly: if cgb { line } else { 0 },
            cmp: if cgb { line as i16 } else { 0 },
            lyc_flag: !cgb,
            mode: 1,
            hblank_at: 256,
            in_hblank: false,
            oam_pulse: false,
            oam_rlock: false,
            oam_wlock: false,
            vram_rlock: false,
            vram_wlock: false,
            first_line: false,
            first_frame: false,
            win_line: 0,
            win_on: false,
            wy_hit: false,
            stat_line: false,
            off_dots: 0,
            frame: vec![0; W * H],
            frame_done: false,
            skip: false,
            pipe: Pipe::default(),
            exact: false,
            fast: false,
        };
        p.blank();
        p
    }

    /// What the first model's boot program leaves in video memory: the cartridge's own
    /// logo, each dot doubled both ways, and the map that shows it.
    pub fn boot_logo(&mut self, logo: &[u8]) {
        let mut at = 0x10;
        for b in logo {
            for nibble in [b >> 4, b & 0xF] {
                let wide = (0..4).fold(0u8, |w, i| w | ((nibble >> i & 1) * 3) << (i * 2));
                for i in [0, 2] {
                    self.vram[at + i] = wide;
                }
                at += 4;
            }
        }
        // The registered-trademark sign that follows the logo.
        for (i, b) in [0x3C, 0x42, 0xB9, 0xA5, 0xB9, 0xA5, 0x42, 0x3C]
            .iter()
            .enumerate()
        {
            self.vram[0x190 + i * 2] = *b;
        }
        for i in 0..12 {
            self.vram[0x1904 + i] = 1 + i as u8;
            self.vram[0x1924 + i] = 13 + i as u8;
        }
        self.vram[0x1910] = 0x19;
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

    /// Whether any cause of a STAT interrupt holds, with `stat` as the enable bits. The
    /// interrupt is asked for when this goes from false to true.
    fn stat_causes(&self, stat: u8) -> bool {
        // The line compare keeps its answer, and its hold on the interrupt, while the
        // screen is off; the others are all false then.
        (stat & 0x40 != 0 && self.lyc_flag)
            || (stat & 0x20 != 0 && self.oam_pulse)
            || (stat & 0x10 != 0 && self.mode == 1)
            || (stat & 0x08 != 0 && self.in_hblank)
    }

    fn update_stat(&mut self, iflag: &mut u8) {
        let line = self.stat_causes(self.stat);
        if line && !self.stat_line {
            *iflag |= 2;
        }
        self.stat_line = line;
    }

    /// Advance by `n` dots. True when the drawing of a visible line just ended (the moment
    /// for a line-by-line video memory copy).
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
        while self.dots >= self.next {
            match self.phase {
                AT_2 => {
                    self.mode = 2;
                    self.oam_pulse = self.line == 0;
                    self.in_hblank = false;
                    self.cmp = self.line as i16;
                    self.oam_wlock = true;
                    self.phase = AT_80;
                    self.next = 80;
                }
                AT_HBLANK | AT_HBLANK_2 => {
                    if self.phase == AT_HBLANK {
                        self.mode = 0;
                        self.oam_rlock = false;
                        self.oam_wlock = false;
                        self.vram_rlock = false;
                        self.vram_wlock = false;
                        hblank = true;
                        self.phase = AT_HBLANK_2;
                        self.next += 1;
                    } else {
                        self.in_hblank = true;
                        self.first_line = false;
                        self.phase = AT_END;
                        self.next = LINE;
                    }
                }
                AT_80 => {
                    // Four dots in which object memory can be written and, on the first
                    // line, video memory still read.
                    self.vram_rlock = !self.first_line;
                    self.oam_wlock = false;
                    self.oam_pulse = false;
                    self.hblank_at =
                        253 + self.drawing_extra() + if self.first_line { 2 } else { 0 };
                    self.pipe.on = false;
                    if self.exact {
                        self.exact_line();
                    } else if !self.skip && !self.first_frame {
                        self.render_line();
                    } else if self.window_counts() {
                        self.win_line = self.win_line.wrapping_add(1);
                    }
                    self.phase = AT_84;
                    self.next = 84;
                }
                AT_84 => {
                    self.mode = 3;
                    self.oam_rlock = true;
                    self.oam_wlock = true;
                    self.vram_rlock = true;
                    self.vram_wlock = true;
                    self.phase = AT_HBLANK;
                    self.next = self.hblank_at;
                }
                AT_END => {
                    self.dots -= LINE;
                    self.line = if self.line == 153 { 0 } else { self.line + 1 };
                    self.start_line();
                }
                V_AT_2 => {
                    if self.line as usize == H {
                        self.mode = 1;
                        self.oam_pulse = false;
                        self.in_hblank = false;
                        *iflag |= 1;
                        self.frame_done = true;
                        self.first_frame = false;
                    }
                    self.cmp = self.line as i16;
                    if self.line == 153 {
                        // (Really at dot 4, which is the same to a program.)
                        self.ly = 0;
                        self.phase = V_AT_8;
                        self.next = 8;
                    } else {
                        self.phase = AT_END;
                        self.next = LINE;
                    }
                }
                V_AT_8 => {
                    self.cmp = -1;
                    self.phase = V_AT_12;
                    self.next = 12;
                }
                _ => {
                    self.cmp = 0;
                    self.phase = AT_END;
                    self.next = LINE;
                }
            }
            self.lyc_flag = self.cmp == self.lyc as i16;
            self.update_stat(iflag);
        }
        hblank
    }

    /// Whether an interrupt the program has enabled (`ie`) is about to be asked for: a
    /// halted processor wakes for it already.
    pub fn irq_soon(&self, ie: u8) -> bool {
        if !self.on() || self.dots + HALT_AHEAD < self.next {
            return false;
        }
        let lyc = |line: i16| self.stat & 0x40 != 0 && line == self.lyc as i16;
        let stat = match self.phase {
            AT_2 => lyc(self.line as i16) || (self.line == 0 && self.stat & 0x20 != 0),
            AT_HBLANK => self.stat & 8 != 0 && self.dots + HALT_AHEAD > self.next,
            AT_HBLANK_2 => self.stat & 8 != 0,
            AT_END => self.stat & 0x20 != 0 && self.line < 144,
            V_AT_2 => {
                if self.line as usize == H && ie & 1 != 0 {
                    return true;
                }
                lyc(self.line as i16) || (self.line as usize == H && self.stat & 0x10 != 0)
            }
            V_AT_12 => lyc(0),
            _ => false,
        };
        stat && ie & 2 != 0 && (!self.stat_line || self.phase == AT_2)
    }

    /// Dot 0 of a line: its number is there, the rest follows two dots on.
    fn start_line(&mut self) {
        self.ly = self.line;
        if (self.line as usize) < H {
            if self.line == 0 {
                // LYC has been compared with 0 since early in line 153.
                self.win_line = 0;
                self.win_on = false;
                self.wy_hit = false;
            } else {
                self.cmp = -1;
            }
            self.mode = 0;
            // (The top line gives its pulse with the rest, two dots on.)
            self.oam_pulse = self.line != 0;
            self.oam_rlock = true;
            if self.line == self.wy {
                self.win_on = true;
                self.wy_hit |= self.lcdc & 0x20 != 0;
            }
            self.phase = AT_2;
        } else {
            self.cmp = -1;
            self.oam_pulse = self.line as usize == H;
            self.phase = V_AT_2;
        }
        self.next = 2;
    }

    /// How many dots longer than 172 the drawing of this line takes.
    fn drawing_extra(&self) -> u32 {
        let mut extra = self.scx as u32 & 7;
        let window = self.window_shows();
        if window {
            extra += 6;
            if self.wx == 0 && extra > 6 {
                // The first model loses a dot starting a window at the very edge of a
                // finely scrolled line.
                extra += 1;
            }
        }
        // (The colour model reads the objects' rows even while objects are off.)
        if self.lcdc & 2 == 0 && !self.cgb {
            return extra;
        }
        // Each object stops the background for 6 dots, and for up to 5 more when it is
        // the first to meet a background tile, by where in the tile it starts.
        let tall = if self.lcdc & 4 != 0 { 16 } else { 8 };
        let mut xs = [0u8; 10];
        let mut n = 0;
        for i in 0..40 {
            let top = self.oam[i * 4] as i32 - 16;
            if (top..top + tall).contains(&(self.line as i32)) {
                xs[n] = self.oam[i * 4 + 1];
                n += 1;
                if n == 10 {
                    break;
                }
            }
        }
        if n == 0 {
            return extra;
        }
        let xs = &mut xs[..n];
        xs.sort_unstable();
        let mut met = u64::MAX;
        for &x in xs.iter() {
            if x >= 168 {
                continue;
            }
            // An object at the very left edge counts as starting a tile; one over the
            // window meets the window's tiles, which start where the window does.
            let (at, layer) = if x == 0 {
                (0, 0)
            } else if window && x > self.wx {
                ((x - self.wx - 1) as u32, 64)
            } else {
                (x as u32 + (self.scx as u32 & 7), 0)
            };
            let tile = (at >> 3) as u64 + layer;
            extra += 6;
            if met != tile {
                met = tile;
                extra += 5u32.saturating_sub(at & 7);
            }
        }
        extra
    }

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xFF40 => self.lcdc,
            0xFF41 => 0x80 | self.stat & 0x78 | u8::from(self.lyc_flag) << 2 | self.mode,
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => self.ly,
            0xFF45 => self.lyc,
            0xFF47 => self.bgp,
            0xFF48 => self.obp[0],
            0xFF49 => self.obp[1],
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            0xFF4F if self.cgb => self.vbk | 0xFE,
            0xFF68 if self.cgb => self.bcps | 0x40,
            // The colours cannot be reached while a line is being sent.
            0xFF69 | 0xFF6B if self.cgb && self.colours_locked() => 0xFF,
            0xFF69 if self.cgb => self.bg_pal[self.bcps as usize & 63],
            0xFF6A if self.cgb => self.ocps | 0x40,
            0xFF6B if self.cgb => self.obj_pal[self.ocps as usize & 63],
            0xFF6C if self.cgb => self.opri | 0xFE,
            _ => 0xFF,
        }
    }

    /// The colour model's palettes are out of reach from a little after a line starts
    /// to be sent until a little after it has ended.
    fn colours_locked(&self) -> bool {
        if !self.on() {
            return false;
        }
        match self.phase {
            AT_HBLANK => self.dots >= if self.first_line { 86 } else { 84 },
            AT_HBLANK_2 | AT_END => {
                (self.line as usize) < H
                    && self.dots < self.hblank_at + if self.fast { 3 } else { 4 }
            }
            _ => false,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8, iflag: &mut u8) {
        // A write while a line is being sent shows from that dot on.
        // (A palette written in the first dots after the line still colours its end.)
        let mid = match self.phase {
            AT_84 | AT_HBLANK => true,
            AT_HBLANK_2 | AT_END => {
                matches!(addr, 0xFF47..=0xFF49)
                    && (self.line as usize) < H
                    && self.dots < self.hblank_at + 2
            }
            _ => false,
        } && self.midline_before(addr, v);
        match addr {
            0xFF40 => {
                let was = self.on();
                self.lcdc = v;
                if was != self.on() {
                    self.line = 0;
                    self.ly = 0;
                    self.win_line = 0;
                    self.win_on = false;
                    self.wy_hit = false;
                    self.off_dots = 0;
                    self.mode = 0;
                    self.in_hblank = false;
                    self.oam_pulse = false;
                    self.oam_rlock = false;
                    self.oam_wlock = false;
                    self.vram_rlock = false;
                    self.vram_wlock = false;
                    if was {
                        self.blank();
                    } else {
                        // The first line is four dots short and starts without the
                        // search for objects.
                        self.dots = 4;
                        self.cmp = 0;
                        self.lyc_flag = self.lyc == 0;
                        self.first_line = true;
                        self.first_frame = true;
                        self.win_on = self.wy == 0;
                        self.wy_hit = self.win_on && v & 0x20 != 0;
                        self.phase = AT_80;
                        self.next = 80;
                    }
                }
            }
            0xFF41 => {
                if !self.cgb && self.stat_causes(0xFF) && !self.stat_line {
                    // The first model enables every cause for a moment on any write.
                    *iflag |= 2;
                    self.stat_line = true;
                }
                self.stat = v & 0x78;
            }
            0xFF42 => self.scy = v,
            0xFF43 => self.scx = v,
            0xFF45 => {
                self.lyc = v;
                if self.on() {
                    self.lyc_flag = self.cmp == v as i16;
                }
            }
            0xFF47 => self.bgp = v,
            0xFF48 => self.obp[0] = v,
            0xFF49 => self.obp[1] = v,
            0xFF4A => {
                let was = self.wy;
                self.wy = v;
                if (self.line as usize) < H && self.on() {
                    // The line is compared with it all the time, not just as a line
                    // begins (the colour model stops a few dots before the line's end).
                    if v == self.line
                        && (mid || !(self.cgb && self.dots >= if self.fast { 454 } else { 450 }))
                    {
                        self.win_on = true;
                    }
                    // And a line's first dots have not been compared yet: on the top
                    // line, and on every line of the first model.
                    if was == self.line && self.dots < 4 && (self.line == 0 || !self.cgb) {
                        self.win_on = v == was;
                        self.wy_hit &= self.win_on;
                    }
                }
            }
            0xFF4B => self.wx = v,
            0xFF4F if self.cgb => self.vbk = v & 1,
            0xFF68 if self.cgb => self.bcps = v & 0xBF,
            0xFF69 if self.cgb => {
                let i = self.bcps as usize & 63;
                if !self.colours_locked() {
                    self.bg_pal[i] = v;
                    self.bg_rgb[i / 2] =
                        u16::from_le_bytes([self.bg_pal[i & !1], self.bg_pal[i | 1]]) & 0x7FFF;
                }
                if self.bcps & 0x80 != 0 {
                    self.bcps = 0x80 | (i as u8 + 1) & 63;
                }
            }
            0xFF6A if self.cgb => self.ocps = v & 0xBF,
            0xFF6B if self.cgb => {
                let i = self.ocps as usize & 63;
                if !self.colours_locked() {
                    self.obj_pal[i] = v;
                    self.obj_rgb[i / 2] =
                        u16::from_le_bytes([self.obj_pal[i & !1], self.obj_pal[i | 1]]) & 0x7FFF;
                }
                if self.ocps & 0x80 != 0 {
                    self.ocps = 0x80 | (i as u8 + 1) & 63;
                }
            }
            0xFF6C if self.cgb => self.opri = v & 1,
            _ => return,
        }
        if matches!(addr, 0xFF40 | 0xFF4A)
            && self.lcdc & 0xA0 == 0xA0
            && self.wy == self.line
            && (self.line as usize) < H
            && (mid || !(self.cgb && self.dots >= if self.fast { 454 } else { 450 }))
        {
            self.wy_hit = true;
        }
        if mid {
            self.midline_after();
        }
        self.update_stat(iflag);
    }

    /// The end of the drawing has moved while the line is being drawn.
    fn retime(&mut self) {
        self.hblank_at = self.hblank_at.clamp(self.dots + 1, LINE - 4);
        if self.phase == AT_HBLANK {
            self.next = self.hblank_at;
        }
    }

    /// The window is read on this line. (The first model reads it, and takes the time
    /// for it, even while the background and with it the window are blank.)
    fn window_shows(&self) -> bool {
        self.window_counts() && (self.cgb || self.wx < 166)
    }

    /// The window's own line counter moves on after this line. (At the very right
    /// edge the first model counts a window it neither reads nor shows.) A window
    /// begins only once a line has met its line register while it was switched on.
    fn window_counts(&self) -> bool {
        self.wy_hit && self.lcdc & 0x20 != 0 && self.wx < 167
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
        if self.window_counts() {
            let map = if lcdc & 0x40 != 0 { 0x1C00 } else { 0x1800 };
            let left = self.wx as i32 - 7;
            let x = left.max(0) as usize;
            if self.window_shows() && (self.cgb || lcdc & 1 != 0) {
                self.tile_row(&mut bg, map, (x as i32 - left) as u8, self.win_line, x);
            }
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
            self.phase,
            self.ly,
        ] {
            w.u8(v);
        }
        w.bytes(&self.bg_pal);
        w.bytes(&self.obj_pal);
        w.u32(self.dots);
        w.u32(self.next);
        w.u32(self.off_dots);
        w.u32(self.hblank_at);
        w.u16(self.cmp as u16);
        w.u16(
            u16::from(self.win_on)
                | u16::from(self.stat_line) << 1
                | u16::from(self.lyc_flag) << 2
                | u16::from(self.in_hblank) << 3
                | u16::from(self.oam_pulse) << 4
                | u16::from(self.oam_rlock) << 5
                | u16::from(self.vram_rlock) << 6
                | u16::from(self.first_line) << 7
                | u16::from(self.oam_wlock) << 8
                | u16::from(self.vram_wlock) << 9
                | u16::from(self.first_frame) << 10
                | u16::from(self.wy_hit) << 11,
        );
        for p in &self.frame {
            w.u16(*p);
        }
        self.pipe.save(w);
    }

    /// A state saved by version 0.2 of the app, which kept less about where in a line the
    /// picture was: it goes on from the start of a line.
    pub fn load_v1(&mut self, r: &mut Reader) -> Result<(), StateError> {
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
        let line = r.u8()?;
        let mode = r.u8()?;
        self.win_line = r.u8()?;
        r.bytes(&mut self.bg_pal)?;
        r.bytes(&mut self.obj_pal)?;
        let _dots = r.u32()?;
        let _next = r.u32()?;
        self.off_dots = r.u32()?;
        let bits = r.u8()?;
        for p in self.frame.iter_mut() {
            *p = r.u16()? & 0x7FFF;
        }
        if line > 153 || mode > 3 || self.off_dots > FRAME {
            return Err(StateError::Damaged);
        }
        // A line that was already drawn is not drawn again.
        self.line = if mode == 2 || line as usize >= H {
            line
        } else {
            line + 1
        };
        self.dots = 0;
        self.first_line = false;
        self.first_frame = false;
        self.in_hblank = false;
        self.vram_rlock = false;
        self.vram_wlock = false;
        self.oam_rlock = false;
        self.oam_wlock = false;
        self.win_on = bits & 2 != 0;
        self.wy_hit = self.win_on && self.lcdc & 0x20 != 0;
        self.stat_line = bits & 4 != 0;
        self.mode = if self.line as usize >= H { 1 } else { 0 };
        let win = (self.win_line, self.win_on);
        self.start_line();
        if self.line != 0 {
            (self.win_line, self.win_on) = (win.0, win.1 || self.line == self.wy);
        }
        self.lyc_flag = self.cmp == self.lyc as i16;
        if !self.on() {
            self.oam_pulse = false;
            self.oam_rlock = false;
            self.mode = 0;
            self.ly = 0;
        }
        self.palettes();
        self.pipe = Pipe::default();
        Ok(())
    }

    fn palettes(&mut self) {
        for i in 0..32 {
            self.bg_rgb[i] =
                u16::from_le_bytes([self.bg_pal[i * 2], self.bg_pal[i * 2 + 1]]) & 0x7FFF;
            self.obj_rgb[i] =
                u16::from_le_bytes([self.obj_pal[i * 2], self.obj_pal[i * 2 + 1]]) & 0x7FFF;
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
        self.phase = r.u8()?;
        self.ly = r.u8()?;
        r.bytes(&mut self.bg_pal)?;
        r.bytes(&mut self.obj_pal)?;
        self.dots = r.u32()?;
        self.next = r.u32()?;
        self.off_dots = r.u32()?;
        self.hblank_at = r.u32()?;
        self.cmp = r.u16()? as i16;
        let bits = r.u16()?;
        self.win_on = bits & 1 != 0;
        self.stat_line = bits & 2 != 0;
        self.lyc_flag = bits & 4 != 0;
        self.in_hblank = bits & 8 != 0;
        self.oam_pulse = bits & 0x10 != 0;
        self.oam_rlock = bits & 0x20 != 0;
        self.vram_rlock = bits & 0x40 != 0;
        self.oam_wlock = bits & 0x100 != 0;
        self.vram_wlock = bits & 0x200 != 0;
        self.first_frame = bits & 0x400 != 0;
        self.wy_hit = bits & 0x800 != 0;
        self.first_line = bits & 0x80 != 0;
        for p in self.frame.iter_mut() {
            *p = r.u16()? & 0x7FFF;
        }
        let visible = (self.line as usize) < H;
        if self.line > 153
            || self.ly > 153
            || self.mode > 3
            || self.phase > V_AT_12
            || (self.phase >= V_AT_2 && visible)
            || (self.phase < AT_END && !visible)
            || self.hblank_at < 253
            || self.dots > 2 * LINE
            || self.next > LINE
            || self.hblank_at > LINE
            || self.off_dots > FRAME
            || !(-1..154).contains(&self.cmp)
        {
            return Err(StateError::Damaged);
        }
        self.pipe = Pipe::load(r)?;
        self.palettes();
        Ok(())
    }
}
