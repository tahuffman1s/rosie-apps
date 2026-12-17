//! The picture, dot by dot: what the console's own drawing circuit does while it sends a
//! line. A fetcher reads a background tile in six dots and hands eight dots of it to a
//! shift register; a dot leaves the register for the screen on every dot of the clock; an
//! object stops both while its own row is read and laid over the register.
//!
//! This is slow, and only needed when a program changes something the circuit looks at
//! while a line is being sent. So the line renderer in `ppu.rs` draws every line at once,
//! and this file takes a line over from its start when such a write arrives: it runs to
//! the dot of the write, lets the write happen, and draws the rest of the line. Another
//! write on the same line picks up from the first one.

use super::{Ppu, Reader, StateError, Writer, W};

/// The fetcher's steps: two dots each for the tile number and the two halves of its row,
/// then waiting for the shift register to run empty.
const F_TILE: u8 = 0;
const F_LOW: u8 = 2;
const F_HIGH_2: u8 = 5;
const F_PUSH: u8 = 6;

/// Where a dot's work goes on from when an object held it up.
const S_DOT: u8 = 0;
const S_OBJECTS: u8 = 1;
const S_OBJ_WAIT: u8 = 2;
const S_OBJ_ATTR: u8 = 3;
const S_OBJ_LOW: u8 = 4;
const S_OBJ_HIGH: u8 = 5;
const S_OBJ_DONE: u8 = 6;

/// No line takes this many steps; a guard against a state that never ends.
const MOST: u16 = 370;

/// The drawing circuit in the middle of a line.
#[derive(Clone, Default)]
pub struct Pipe {
    /// This line is being drawn here and not by the line renderer.
    pub on: bool,
    /// Steps (dots) done, and how many the whole line takes as things stand.
    steps: u16,
    len: u16,
    done: bool,
    draw: bool,
    timed: bool,
    /// The place in the line of the next dot to leave the register: -16 at the start,
    /// 0 for the first one seen. And the place on the glass, which a quirk of the first
    /// model can leave behind.
    pos: i16,
    lcd_x: u8,
    stage: u8,
    timer: u8,
    /// The fetcher.
    fstate: u8,
    tile: u8,
    attr: u8,
    lo: u8,
    hi: u8,
    map_at: u16,
    data_at: u16,
    fetch_y: u8,
    /// The background's shift register: both halves, how many dots are left in it, and
    /// the tile's attributes.
    bg_lo: u8,
    bg_hi: u8,
    bg_n: u8,
    bg_attr: u8,
    /// The objects' register: colour, the object's attributes and its rank, dot by dot.
    ob_px: [u8; 8],
    ob_attr: [u8; 8],
    ob_rank: [u8; 8],
    ob_n: u8,
    /// The objects on this line, right-most first (the next one is the last).
    obj_x: [u8; 10],
    obj_y: [u8; 10],
    obj_i: [u8; 10],
    n_obj: u8,
    in_obj: bool,
    abort: bool,
    obj_tile: u8,
    obj_attr: u8,
    obj_lo: u8,
    obj_hi: u8,
    /// The window: begun on this line, its first tile still on its way, the tile column
    /// and row being read, and the row the next start will show.
    win: bool,
    win_first: bool,
    win_tile: u8,
    win_row: u8,
    win_line: u8,
    insert: bool,
    no_insert: bool,
    wx_new: bool,
    fine: bool,
    /// What a late change of the tile data area makes the colour model read.
    sel_glitch: bool,
    last_sel: bool,
    sel_data: u8,
    wx_glitch: bool,
    lcdc_soon: bool,
    lcdc_new: u8,
    /// The circuit as it was when this line's window began (colour model): a window
    /// switched off in its first dots has never been. Not kept in a saved state.
    undo: Option<Box<Pipe>>,
}

impl Pipe {
    /// The circuit as a line's drawing begins.
    fn begin(p: &Ppu) -> Pipe {
        let mut s = Pipe {
            on: true,
            pos: -16,
            bg_n: 8,
            draw: !p.skip && !p.first_frame,
            // The line renderer has counted this line's window row already.
            win_line: p.win_line.wrapping_sub(u8::from(p.window_counts())),
            ..Pipe::default()
        };
        if p.first_line {
            return s;
        }
        // Up to ten objects on a line, kept sorted with the left-most last; of two at
        // the same place the one earlier in memory comes first.
        let tall = if p.lcdc & 4 != 0 { 16 } else { 8 };
        for i in 0..40 {
            let (y, x) = (p.oam[i * 4], p.oam[i * 4 + 1]);
            let top = y as i32 - 16;
            if !(top..top + tall).contains(&(p.line as i32)) {
                continue;
            }
            let n = s.n_obj as usize;
            let j = (0..n).find(|j| s.obj_x[*j] <= x).unwrap_or(n);
            s.obj_x.copy_within(j..n, j + 1);
            s.obj_y.copy_within(j..n, j + 1);
            s.obj_i.copy_within(j..n, j + 1);
            (s.obj_x[j], s.obj_y[j], s.obj_i[j]) = (x, y, i as u8);
            s.n_obj += 1;
            if s.n_obj == 10 {
                break;
            }
        }
        s
    }

    fn run(&mut self, p: &mut Ppu, steps: i32) {
        while !self.done && (self.steps as i32) < steps {
            self.step(p);
        }
    }

    fn finish(&mut self, p: &mut Ppu) {
        while !self.done {
            self.step(p);
        }
        self.len = self.steps;
    }

    /// The place objects are compared with: eight to the right of the dot about to
    /// leave, and zero all through the dots thrown away at the start.
    fn match_x(&self) -> u8 {
        if self.pos < -8 {
            0
        } else {
            (self.pos + 8) as u8
        }
    }

    /// One dot of the clock.
    fn step(&mut self, p: &mut Ppu) {
        self.steps += 1;
        if self.timer > 0 {
            self.timer -= 1;
            return;
        }
        let dmg = !p.cgb;
        if self.stage == S_DOT {
            self.stage = S_OBJECTS;
            if !self.win && p.win_on && self.win_enabled(p) {
                let (wx, pos) = (p.wx as i16, self.pos);
                let mut start = false;
                if wx == 0 {
                    start =
                        pos == -7 || (pos == -16 && p.scx & 7 != 0) || (-15..=-8).contains(&pos);
                } else if wx < 166 + i16::from(!dmg) {
                    if wx == pos + 7 {
                        start = true;
                    } else if dmg && wx == pos + 6 && !self.wx_new {
                        // The first model also starts a window it has just missed, a
                        // dot late.
                        start = true;
                    }
                }
                if start {
                    if !dmg {
                        let mut was = self.clone();
                        was.undo = None;
                        self.undo = Some(Box::new(was));
                    }
                    self.win_row = self.win_line;
                    self.win_line = self.win_line.wrapping_add(1);
                    self.win_tile = 0;
                    self.bg_n = 0;
                    self.win = true;
                    self.fstate = F_TILE;
                    self.win_first = true;
                    if wx == 0 && p.scx & 7 != 0 {
                        // (One dot is lost here.)
                        return;
                    }
                } else if dmg && wx == 166 && pos == 159 {
                    self.win_line = self.win_line.wrapping_add(1);
                }
            }
        }
        if self.stage == S_OBJECTS {
            // A window that is met again where it already runs pushes one empty dot in.
            let at = (self.pos + 7) as u8;
            if p.wx == at
                && (dmg || p.wx == 0)
                && self.win
                && !self.win_first
                && self.fstate == F_TILE
                && self.bg_n == 8
            {
                self.insert = true;
            }
        }
        loop {
            match self.stage {
                S_OBJECTS => {
                    let at = self.match_x();
                    while self.n_obj > 0 && self.obj_x[self.n_obj as usize - 1] < at {
                        self.n_obj -= 1;
                    }
                    // The colour model reads an object's row even when objects are off.
                    if self.n_obj > 0
                        && (p.lcdc & 2 != 0 || !dmg)
                        && self.obj_x[self.n_obj as usize - 1] == at
                    {
                        self.in_obj = true;
                        self.stage = S_OBJ_WAIT;
                    } else {
                        break;
                    }
                }
                S_OBJ_WAIT => {
                    if self.abort {
                        break;
                    }
                    // The background's tile is read to its end first.
                    let wait = self.fstate < F_HIGH_2 || self.bg_n == 0;
                    self.fetch(p);
                    if !wait {
                        self.stage = S_OBJ_ATTR;
                    }
                    return;
                }
                S_OBJ_ATTR => {
                    if self.abort {
                        break;
                    }
                    self.fetch(p);
                    let i = self.obj_i[self.n_obj as usize - 1] as usize * 4;
                    self.obj_tile = p.oam[i + 2];
                    self.obj_attr = p.oam[i + 3];
                    self.timer = 1;
                    self.stage = S_OBJ_LOW;
                    return;
                }
                S_OBJ_LOW => {
                    if self.abort {
                        break;
                    }
                    self.obj_lo = p.vram[self.obj_row(p)];
                    self.timer = 1;
                    self.stage = S_OBJ_HIGH;
                    return;
                }
                S_OBJ_HIGH => {
                    if self.abort {
                        break;
                    }
                    self.in_obj = false;
                    self.obj_hi = p.vram[self.obj_row(p) + 1];
                    self.stage = S_OBJ_DONE;
                    return;
                }
                _ => {
                    self.overlay(p);
                    self.sel_data = self.obj_hi;
                    self.n_obj -= 1;
                    self.stage = S_OBJECTS;
                }
            }
        }
        self.abort = false;
        self.in_obj = false;
        self.pixel(p);
        self.fetch(p);
        self.stage = S_DOT;
        if self.pos >= W as i16 || self.steps >= MOST {
            self.end(p);
        }
    }

    /// Where in video memory the row of the object being read is.
    fn obj_row(&self, p: &Ppu) -> usize {
        // The height is looked at again for each half: a change between the two mixes
        // rows.
        let tall = self.flcdc(p) & 4 != 0;
        let mask = if tall { 15 } else { 7 };
        let y = self.obj_y[self.n_obj as usize - 1];
        let mut row = p.line.wrapping_sub(y) & mask;
        if self.obj_attr & 0x40 != 0 {
            row ^= mask;
        }
        let tile = if tall {
            self.obj_tile & 0xFE
        } else {
            self.obj_tile
        };
        tile as usize * 16
            + row as usize * 2
            + if p.cgb && self.obj_attr & 8 != 0 {
                0x2000
            } else {
                0
            }
    }

    /// Lay the object's row over the objects' register: a dot is taken where there is
    /// none yet, or where the one there is of lower rank.
    fn overlay(&mut self, p: &Ppu) {
        for i in self.ob_n as usize..8 {
            self.ob_px[i] = 0;
        }
        self.ob_n = 8;
        // Rank is the place in memory on the colour model unless the program asked for
        // the first model's rule, where the first one read keeps the dot.
        let rank = if p.cgb && p.opri == 0 {
            self.obj_i[self.n_obj as usize - 1]
        } else {
            0
        };
        for i in 0..8 {
            let b = if self.obj_attr & 0x20 != 0 { i } else { 7 - i };
            let c = (self.obj_lo >> b) & 1 | ((self.obj_hi >> b) & 1) << 1;
            if c != 0 && (self.ob_px[i] == 0 || self.ob_rank[i] > rank) {
                self.ob_px[i] = c;
                self.ob_attr[i] = self.obj_attr;
                self.ob_rank[i] = rank;
            }
        }
    }

    /// The control register as the fetcher sees it: on the first model a write reaches
    /// it a dot before it reaches the mixing of dots.
    fn flcdc(&self, p: &Ppu) -> u8 {
        if self.lcdc_soon {
            self.lcdc_new
        } else {
            p.lcdc
        }
    }

    /// The window's switch as the start of a window sees it: off as early as the
    /// fetcher sees it, on only when the rest does.
    fn win_enabled(&self, p: &Ppu) -> bool {
        p.lcdc & self.flcdc(p) & 0x20 != 0
    }

    fn fetch_row(&self, p: &Ppu) -> u8 {
        if self.win {
            self.win_row
        } else {
            p.line.wrapping_add(p.scy)
        }
    }

    fn data_addr(&mut self, p: &Ppu) -> u16 {
        // The first models and the early colour ones look at the scroll again for each
        // half of the row.
        let y = self.fetch_row(p);
        self.last_sel = self.flcdc(p) & 0x10 != 0;
        let base = if self.last_sel {
            self.tile as u16 * 16
        } else {
            (0x1000 + self.tile as i8 as i32 * 16) as u16
        };
        let flip = if self.attr & 0x40 != 0 { 7 } else { 0 };
        base + if self.attr & 8 != 0 { 0x2000 } else { 0 } + ((y & 7) ^ flip) as u16 * 2
    }

    /// What the colour model reads in place of a half row when the tile data area is
    /// switched in the very dot of the read.
    fn sel_glitched(&self) -> Option<u8> {
        if !self.sel_glitch {
            return None;
        }
        if self.last_sel {
            // Switched on: what was read last is seen again, unless the tile's number is
            // in the upper half.
            (self.tile & 0x80 == 0).then_some(self.tile)
        } else {
            Some(self.sel_data)
        }
    }

    /// One step of the fetcher.
    fn fetch(&mut self, p: &Ppu) {
        match self.fstate {
            0 => {
                self.wx_check(p);
                if self.flcdc(p) & 0x20 == 0 && !self.win_first {
                    // The window can be switched off in the middle of a line; the
                    // background goes on from the next tile.
                    self.win = false;
                }
                let bit = if self.win { 0x40 } else { 8 };
                let map = if self.flcdc(p) & bit != 0 {
                    0x1C00
                } else {
                    0x1800
                };
                let y = self.fetch_row(p);
                let x = if self.win {
                    self.win_tile
                } else if self.pos < -8 {
                    p.scx >> 3
                } else {
                    let late = i16::from(p.cgb && !self.in_obj);
                    ((p.scx as i16 + self.pos + 8 - late) / 8) as u8 & 31
                };
                self.fetch_y = y;
                self.map_at = map + x as u16 + (y as u16 / 8) * 32;
                self.fstate = 1;
            }
            1 => {
                if !self.wx_glitch {
                    self.tile = p.vram[self.map_at as usize];
                    if p.cgb {
                        self.attr = p.vram[0x2000 + self.map_at as usize];
                    }
                }
                self.fstate = F_LOW;
            }
            2 => {
                self.wx_check(p);
                self.data_at = self.data_addr(p);
                self.fstate = 3;
            }
            3 => {
                if self.wx_glitch {
                    self.lo = self.hi;
                } else {
                    let read = p.vram[self.data_at as usize];
                    self.lo = self.sel_glitched().unwrap_or(read);
                    if self.last_sel && self.sel_glitch {
                        self.sel_data = read;
                    }
                }
                self.fstate = 4;
            }
            4 => {
                self.wx_check(p);
                self.data_at = self.data_addr(p) + 1;
                self.fstate = F_HIGH_2;
            }
            5 => {
                if self.wx_glitch {
                    self.hi = self.lo;
                } else {
                    let read = p.vram[self.data_at as usize];
                    self.hi = self.sel_glitched().unwrap_or(read);
                    self.sel_data = read;
                }
                if self.win {
                    self.win_tile = (self.win_tile + 1) & 31;
                }
                self.fstate = F_PUSH;
                self.push(p);
            }
            _ => self.push(p),
        }
    }

    /// The colour model reads nothing for a tile whose fetch begins in the dot the
    /// window would start.
    fn wx_check(&mut self, p: &Ppu) {
        if !p.cgb {
            return;
        }
        if p.lcdc & 0x20 == 0 || !p.wy_hit {
            self.wx_glitch = false;
        } else if p.wx == 0 {
            self.wx_glitch = self.pos <= -8 || (self.pos == -7 && self.fine);
        } else {
            self.wx_glitch = (self.pos + 7 + i16::from(self.win_first)) as u8 == p.wx;
        }
    }

    /// Hand the fetched row to the shift register once that is empty.
    fn push(&mut self, p: &Ppu) {
        if self.bg_n > 0 {
            return;
        }
        if p.wy_hit && self.flcdc(p) & 0x20 == 0 && !p.cgb && !self.no_insert {
            // The first model, with the window switched off where it would have begun:
            // one empty dot goes out before the tile.
            let at = self.pos + 7;
            let at = if (0..=167).contains(&at) { at } else { 0 };
            if p.wx as i16 == at {
                (self.bg_lo, self.bg_hi, self.bg_n, self.bg_attr) = (0, 0, 1, 0);
                return;
            }
        }
        let flip = self.attr & 0x20 != 0;
        self.bg_lo = if flip {
            self.lo.reverse_bits()
        } else {
            self.lo
        };
        self.bg_hi = if flip {
            self.hi.reverse_bits()
        } else {
            self.hi
        };
        self.bg_n = 8;
        self.bg_attr = self.attr;
        self.fstate = F_TILE;
    }

    /// A dot leaves the registers, if there is one, and is mixed and sent to the glass.
    fn pixel(&mut self, p: &mut Ppu) {
        let lcdc = p.lcdc;
        // Nothing moves while an object at the very left edge waits to be read.
        if self.n_obj != 0 && (lcdc & 2 != 0 || p.cgb) && self.obj_x[self.n_obj as usize - 1] == 0 {
            return;
        }
        if self.bg_n == 0 {
            return;
        }
        let (mut bg, battr) = if self.insert {
            self.insert = false;
            (0, 0)
        } else {
            let c = self.bg_lo >> 7 | (self.bg_hi >> 7) << 1;
            self.bg_lo <<= 1;
            self.bg_hi <<= 1;
            self.bg_n -= 1;
            (c, self.bg_attr)
        };
        let mut obj = (0, 0);
        if self.ob_n > 0 {
            obj = (self.ob_px[0], self.ob_attr[0]);
            self.ob_px.copy_within(1.., 0);
            self.ob_attr.copy_within(1.., 0);
            self.ob_rank.copy_within(1.., 0);
            self.ob_n -= 1;
        }
        if self.pos < -8 {
            // The dots thrown away at the start: eight, and as many more as the fine
            // scroll says, counted against the scroll register as it is in each dot.
            if (self.pos & 7) as u8 == p.scx & 7
                || (self.win_first && self.pos & 7 == 6 && p.scx & 7 == 7)
            {
                self.pos = -8;
            } else if self.pos == -9 {
                self.pos = -16;
                return;
            } else {
                self.fine = true;
            }
        }
        self.win_first = false;
        if self.pos < 0 {
            self.pos += 1;
            return;
        }
        let (c, attr) = obj;
        let mut behind = (battr | attr) & 0x80 != 0;
        let mut obj = c != 0 && lcdc & 2 != 0;
        if lcdc & 1 == 0 {
            if p.cgb {
                // Bit 0 on the colour model: the background loses its say over objects.
                behind = false;
            } else {
                bg = 0;
            }
        }
        if bg != 0 && behind {
            obj = false;
        }
        let colour = match (obj, p.cgb) {
            (true, true) => p.obj_rgb[(attr as usize & 7) * 4 + c as usize],
            (true, false) => (p.obp[(attr as usize >> 4) & 1] >> (c * 2) & 3) as u16,
            (false, true) => p.bg_rgb[(battr as usize & 7) * 4 + bg as usize],
            (false, false) => (p.bgp >> (bg * 2) & 3) as u16,
        };
        if self.draw && (self.lcd_x as usize) < W {
            p.frame[p.line as usize * W + self.lcd_x as usize] = colour;
        }
        self.pos += 1;
        self.lcd_x += 1;
    }

    /// The line is through.
    fn end(&mut self, p: &mut Ppu) {
        self.done = true;
        if self.draw {
            // Where the glass fell behind, the last colour stays to the edge.
            let row = &mut p.frame[p.line as usize * W..][..W];
            for x in self.lcd_x as usize..W {
                row[x] = if x == 0 {
                    if p.cgb {
                        p.bg_rgb[0]
                    } else {
                        0
                    }
                } else {
                    row[x - 1]
                };
            }
        }
    }

    pub fn save(&self, w: &mut Writer) {
        w.u8(u8::from(self.on));
        if !self.on {
            return;
        }
        w.u16(self.steps);
        w.u16(self.len);
        w.u16(self.pos as u16);
        w.u16(self.map_at);
        w.u16(self.data_at);
        w.u16(
            u16::from(self.done)
                | u16::from(self.draw) << 1
                | u16::from(self.in_obj) << 2
                | u16::from(self.abort) << 3
                | u16::from(self.win) << 4
                | u16::from(self.win_first) << 5
                | u16::from(self.insert) << 6
                | u16::from(self.no_insert) << 7
                | u16::from(self.wx_new) << 8
                | u16::from(self.fine) << 9
                | u16::from(self.sel_glitch) << 10
                | u16::from(self.last_sel) << 11
                | u16::from(self.wx_glitch) << 12,
        );
        for v in [
            self.lcd_x,
            self.stage,
            self.timer,
            self.fstate,
            self.tile,
            self.attr,
            self.lo,
            self.hi,
            self.fetch_y,
            self.bg_lo,
            self.bg_hi,
            self.bg_n,
            self.bg_attr,
            self.ob_n,
            self.n_obj,
            self.obj_tile,
            self.obj_attr,
            self.obj_lo,
            self.obj_hi,
            self.win_tile,
            self.win_row,
            self.win_line,
            self.sel_data,
        ] {
            w.u8(v);
        }
        for a in [&self.ob_px, &self.ob_attr, &self.ob_rank] {
            w.bytes(a);
        }

        for a in [&self.obj_x, &self.obj_y, &self.obj_i] {
            w.bytes(a);
        }
    }

    pub fn load(r: &mut Reader) -> Result<Pipe, StateError> {
        let mut s = Pipe {
            on: r.u8()? != 0,
            ..Pipe::default()
        };
        if !s.on {
            return Ok(s);
        }
        s.steps = r.u16()?;
        s.len = r.u16()?;
        s.pos = r.u16()? as i16;
        s.map_at = r.u16()?;
        s.data_at = r.u16()?;
        let bits = r.u16()?;
        s.done = bits & 1 != 0;
        s.draw = bits & 2 != 0;
        s.in_obj = bits & 4 != 0;
        s.abort = bits & 8 != 0;
        s.win = bits & 0x10 != 0;
        s.win_first = bits & 0x20 != 0;
        s.insert = bits & 0x40 != 0;
        s.no_insert = bits & 0x80 != 0;
        s.wx_new = bits & 0x100 != 0;
        s.fine = bits & 0x200 != 0;
        s.sel_glitch = bits & 0x400 != 0;
        s.last_sel = bits & 0x800 != 0;
        s.wx_glitch = bits & 0x1000 != 0;
        for v in [
            &mut s.lcd_x,
            &mut s.stage,
            &mut s.timer,
            &mut s.fstate,
            &mut s.tile,
            &mut s.attr,
            &mut s.lo,
            &mut s.hi,
            &mut s.fetch_y,
            &mut s.bg_lo,
            &mut s.bg_hi,
            &mut s.bg_n,
            &mut s.bg_attr,
            &mut s.ob_n,
            &mut s.n_obj,
            &mut s.obj_tile,
            &mut s.obj_attr,
            &mut s.obj_lo,
            &mut s.obj_hi,
            &mut s.win_tile,
            &mut s.win_row,
            &mut s.win_line,
            &mut s.sel_data,
        ] {
            *v = r.u8()?;
        }
        r.bytes(&mut s.ob_px)?;
        r.bytes(&mut s.ob_attr)?;
        r.bytes(&mut s.ob_rank)?;
        r.bytes(&mut s.obj_x)?;
        r.bytes(&mut s.obj_y)?;
        r.bytes(&mut s.obj_i)?;
        if s.steps > MOST
            || s.len > MOST
            || !(-16..=W as i16).contains(&s.pos)
            || s.map_at >= 0x2000
            || s.data_at >= 0x4000
            || s.stage > S_OBJ_DONE
            || s.fstate > F_PUSH
            || s.bg_n > 8
            || s.ob_n > 8
            || s.n_obj > 10
            || s.obj_i.iter().any(|i| *i >= 40)
            || (s.stage > S_OBJECTS && s.n_obj == 0)
        {
            return Err(StateError::Damaged);
        }
        Ok(s)
    }
}

impl Ppu {
    /// How many steps of the circuit are over when a write in this cycle reaches a
    /// register.
    fn pipe_steps(&self) -> i32 {
        self.dots as i32 - 85 - if self.first_line { 2 } else { 0 }
    }

    /// A register is written while the line is being sent (or in the last dots before):
    /// draw up to the write. True when there is something to do after it.
    pub(super) fn midline_before(&mut self, addr: u16, v: u8) -> bool {
        let (early, glitch) = match (addr, self.cgb) {
            // The first model's picture registers go through a dot or two of something
            // in between.
            (0xFF40, false) => (-2, true),
            (0xFF47..=0xFF49, false) => (-2, true),
            (0xFF42, false) => (-2, false),
            (0xFF43, false) => (-2, false),
            (0xFF4B, false) => (0, true),
            (0xFF40, true) => (-1, true),
            (0xFF47..=0xFF49, true) => (-1, false),
            // (At twice the speed a write sits a dot earlier against the picture.)
            (0xFF42 | 0xFF43, true) if self.fast => (-1, false),
            (0xFF42 | 0xFF43, true) => (0, false),
            (0xFF4B, true) => (1, false),
            // The window's line is taken a while before the window can begin.
            (0xFF4A, true) if !self.fast => (5, false),
            (0xFF4A, _) => (1, false),
            (0xFF69 | 0xFF6B | 0xFF6C, true) => (0, false),
            _ => return false,
        };
        let mut pipe = std::mem::take(&mut self.pipe);
        if !pipe.on {
            pipe = Pipe::begin(self);
        }
        // What moves the end of the line is measured against the line without it.
        pipe.timed = matches!(addr, 0xFF40 | 0xFF43 | 0xFF4A | 0xFF4B);
        if pipe.timed {
            let mut plain = pipe.clone();
            plain.draw = false;
            plain.finish(self);
            pipe.len = plain.len;
        }
        let at = self.pipe_steps() + early;
        pipe.run(self, at);
        if addr == 0xFF40 && self.cgb && !self.fast && self.lcdc & !v & 0x20 != 0 {
            // The colour model's window, switched off in its first dots, has not
            // begun: go back to before it and come here again without it.
            if let Some(was) = pipe.undo.take() {
                if at - was.steps as i32 <= 3 {
                    let (len, timed) = (pipe.len, pipe.timed);
                    pipe = *was;
                    (pipe.len, pipe.timed) = (len, timed);
                    self.lcdc &= !0x20;
                    pipe.run(self, at);
                }
            }
        }
        if glitch && !pipe.done {
            match addr {
                0xFF40 if !self.cgb => {
                    let mut old = self.lcdc;
                    if pipe.pos == 0 {
                        // The first dot of a line sees the background and the objects
                        // go off at once.
                        old &= v | !3;
                    }
                    if v & 2 == 0 && pipe.in_obj {
                        old &= !2;
                    }
                    if old & 0x20 != 0 && v & 0x20 == 0 && pipe.win_first {
                        // A window switched off before its first tile is out leaves no
                        // empty dot behind.
                        pipe.no_insert = true;
                    }
                    pipe.lcdc_write(self, old);
                    (pipe.lcdc_soon, pipe.lcdc_new) = (true, v);
                    pipe.run(self, at + 1);
                    pipe.lcdc_soon = false;
                    pipe.lcdc_write(self, v);
                }
                0xFF40 => {
                    // The colour model lets go of the tile data area a dot after the
                    // rest, and the row read in that dot comes out wrong. A window or
                    // a background switched on is seen a dot late as well.
                    let sel = self.lcdc & !v & 0x10 != 0 && !self.fast;
                    let late = !self.lcdc & v & 0x21 | if sel { 0x10 } else { 0 };
                    self.lcdc = v ^ late;
                    pipe.run(self, at + 1);
                    self.lcdc = v;
                    if sel {
                        pipe.sel_glitch = true;
                        pipe.run(self, at + 2);
                        pipe.sel_glitch = false;
                    }
                }
                0xFF4B => {
                    self.wx = v;
                    pipe.wx_new = true;
                    pipe.run(self, at + 1);
                    pipe.wx_new = false;
                }
                _ => {
                    // A palette is both the old and the new one for a dot.
                    let reg = match addr {
                        0xFF47 => &mut self.bgp,
                        0xFF48 => &mut self.obp[0],
                        _ => &mut self.obp[1],
                    };
                    if pipe.pos == 0 {
                        // (But not where the first dot of a line is about to go out.)
                        *reg = v;
                    } else {
                        *reg |= v;
                    }
                    pipe.run(self, at + 1);
                }
            }
        }
        self.pipe = pipe;
        true
    }

    /// A whole line drawn dot by dot.
    pub(super) fn exact_line(&mut self) {
        if self.window_counts() {
            self.win_line = self.win_line.wrapping_add(1);
        }
        let mut pipe = Pipe::begin(self);
        pipe.finish(self);
        self.win_line = pipe.win_line;
    }

    /// The write has happened: draw the rest of the line as things now stand.
    pub(super) fn midline_after(&mut self) {
        if !self.on() {
            self.pipe.on = false;
            return;
        }
        let mut ahead = self.pipe.clone();
        ahead.finish(self);
        self.win_line = ahead.win_line;
        let was = self.pipe.len;
        if self.pipe.timed && ahead.len != was {
            // The line got longer or shorter by what was written.
            self.hblank_at = (self.hblank_at as i32 + ahead.len as i32 - was as i32) as u32;
            self.retime();
        }
    }
}

impl Pipe {
    /// The control register changes under the circuit: on the first model an object
    /// being read when objects go off is dropped where it stands.
    fn lcdc_write(&mut self, p: &mut Ppu, v: u8) {
        if !p.cgb && p.lcdc & 2 != 0 && v & 2 == 0 && self.in_obj {
            self.abort = true;
            self.timer = 0;
        }
        p.lcdc = v;
    }
}
