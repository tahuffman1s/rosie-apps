//! The renderer: flat-shaded shapes with ink lines around them, as dots of the panel.
//!
//! The look is Inkfiend's and Inkboy's: a dot is black when the grey there is darker than
//! its place in a 4 by 4 pattern **fixed to the screen** (Tusche's ordered pattern).
//! What is new is what that makes cheap:
//!
//! - **The camera stands still, so the room is drawn once.** The floor and its blocks are
//!   drawn when a floor begins ([`Raster::bake`]) and kept: greys, depths, and which shape
//!   each dot belongs to. A picture puts the room back only in the tiles the figures were
//!   in, and draws the figures over it.
//! - **A shape is one grey a face.** With the pattern fixed to the screen, a figure that
//!   moves keeps the dots inside it: only its edges turn. That is the least a moving
//!   thing can ask of the panel, and why it can be sent so often (`pace`).
//! - **Ink lines come last.** A dot whose neighbour belongs to another shape is black, so
//!   that a white blade is clear on a white floor; before the dark around the island the
//!   line is white, so that a black hood is clear there too.
//!
//! It draws at the panel's own resolution, 800 by 960, into tiles of 20 by 20.

use crate::math::{v2, v3, Place, V2, V3};

pub const W: usize = 800;
pub const H: usize = 960;
pub const TILE: usize = 20;
pub const COLS: usize = W / TILE;
pub const ROWS: usize = H / TILE;
pub const N: usize = COLS * ROWS;

/// Whose dots: nothing (the ink around the islands), the floor, a mark on the floor.
const VOID: u8 = 0;
const FLOOR: u8 = 1;
const MARK: u8 = 2;
/// Shapes that move are numbered from here; those of the room below it.
const MOVING: u8 = 100;
/// Words: one below, as their plates get no white line.
const SIGN: u8 = MOVING - 1;

/// How far apart the depths are kept: 1/distance times this fits 16 bits from 7 units on.
const DEPTH: f32 = 450_000.0;
/// Fraction bits of a depth while it is stepped along a row.
const FRAC: u32 = 11;

/// The greys of a material, from its side in the dark to its side in the light.
#[derive(Clone, Copy, Debug)]
pub struct Paint(pub u8, pub u8);

pub const BLACK: Paint = Paint(0, 30);
pub const INKY: Paint = Paint(0, 0);
pub const WHITE: Paint = Paint(190, 255);
pub const PAPER: Paint = Paint(255, 255);
pub const STONE: Paint = Paint(70, 240);
pub const GREY: Paint = Paint(50, 190);

/// The camera: above the near edge, looking down at the middle of the island.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    eye: V3,
    sin: f32,
    cos: f32,
    zoom: f32,
    mid: (f32, f32),
}

impl Default for Camera {
    fn default() -> Camera {
        let (sin, cos) = 58f32.to_radians().sin_cos();
        Camera {
            eye: v3(0.0, 17.2, -11.6),
            sin,
            cos,
            zoom: 1440.0,
            mid: (W as f32 / 2.0, H as f32 / 2.0 + 16.0),
        }
    }
}

/// A point on the screen: across, down, and its depth (bigger is nearer).
#[derive(Clone, Copy, Debug, Default)]
pub struct Dot3 {
    pub x: f32,
    pub y: f32,
    pub d: f32,
}

impl Camera {
    /// For the picture on the title screen: closer.
    pub fn close_up() -> Camera {
        let (sin, cos) = 24f32.to_radians().sin_cos();
        Camera {
            eye: v3(0.1, 5.2, -9.4),
            sin,
            cos,
            zoom: 1040.0,
            mid: (W as f32 / 2.0, H as f32 / 2.0 - 78.0),
        }
    }

    /// The place on the floor under a point of the screen: where a pen is.
    pub fn floor(&self, x: f32, y: f32) -> V2 {
        let (right, up) = ((x - self.mid.0) / self.zoom, (self.mid.1 - y) / self.zoom);
        // The ray through it, down to the floor.
        let down = (self.sin - up * self.cos).max(0.05);
        let k = self.eye.y / down;
        v2(
            self.eye.x + right * k,
            self.eye.z + (self.cos + up * self.sin) * k,
        )
    }

    pub fn show(&self, p: V3) -> Dot3 {
        let r = p - self.eye;
        let up = r.y * self.cos + r.z * self.sin;
        let away = (r.z * self.cos - r.y * self.sin).max(1.0);
        let k = self.zoom / away;
        Dot3 {
            x: self.mid.0 + r.x * k,
            y: self.mid.1 - up * k,
            d: (DEPTH / away).min(65_000.0),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// Over what is farther away.
    Solid(u8),
    /// On the floor only: a mark with a line around it.
    Mark,
    /// On the floor only: darker, no line.
    Shade,
    /// The floor is gone here.
    Hole,
    /// Only where the floor is gone: the cut edge of the paper.
    Edge(u8),
}

/// A point of a flat face, and its depth's steps across and down.
type Plane = (Dot3, f32, f32);

struct Layer {
    grey: Vec<u8>,
    depth: Vec<u16>,
    who: Vec<u8>,
}

impl Layer {
    fn new() -> Layer {
        Layer {
            grey: vec![0; W * H],
            depth: vec![0; W * H],
            who: vec![VOID; W * H],
        }
    }
}

pub struct Raster {
    pub cam: Camera,
    now: Layer,
    room: Layer,
    /// Tiles drawn in for this picture, and for the last one.
    touched: Vec<bool>,
    was: Vec<bool>,
    baking: bool,
    next: u8,
    /// The picture as dots, 0 or 255.
    pub dots: Vec<u8>,
    left: Vec<f32>,
    right: Vec<f32>,
    /// The greys from which a dot is light, for each place in the pattern, row by row,
    /// and the pattern's side: Tusche's ordered pattern, 4 by 4 (the middle of each
    /// step, from 8 to 248), unless blue noise is chosen ([`Raster::set_blue`]).
    steps: Vec<u16>,
    side: usize,
}

impl Default for Raster {
    fn default() -> Raster {
        Raster {
            cam: Camera::default(),
            now: Layer::new(),
            room: Layer::new(),
            touched: vec![false; N],
            was: vec![false; N],
            baking: false,
            next: MOVING,
            dots: vec![0; W * H],
            left: vec![0.0; H],
            right: vec![0.0; H],
            steps: steps_of(&tusche::Pattern::bayer4()),
            side: 4,
        }
    }
}

/// A pattern's thresholds, row by row.
fn steps_of(p: &tusche::Pattern) -> Vec<u16> {
    (0..p.height()).flat_map(|y| p.row(y).to_vec()).collect()
}

const LIGHT: V3 = v3(-0.48, 0.74, -0.47);

/// The grey of a face looking along `n`, in few steps: a face that turns a little keeps
/// its dots.
fn shade(p: Paint, n: V3) -> u8 {
    let k = ((n.dot(LIGHT) * 0.5 + 0.5) * 5.0).round() / 5.0;
    (p.0 as f32 + (p.1 as f32 - p.0 as f32) * k.clamp(0.0, 1.0)) as u8
}

impl Raster {
    /// Draw a new room: everything drawn until [`baked`](Self::baked) stays.
    pub fn bake(&mut self) {
        self.now.grey.fill(0);
        self.now.depth.fill(0);
        self.now.who.fill(VOID);
        self.baking = true;
        self.next = MARK + 1;
    }

    pub fn baked(&mut self) {
        self.room.grey.copy_from_slice(&self.now.grey);
        self.room.depth.copy_from_slice(&self.now.depth);
        self.room.who.copy_from_slice(&self.now.who);
        self.baking = false;
        self.touched.fill(true);
        self.was.fill(true);
    }

    /// Begin a picture: the room is put back where the last one drew.
    pub fn begin(&mut self) {
        for i in 0..N {
            if self.touched[i] {
                let (x, y) = (i % COLS * TILE, i / COLS * TILE);
                for row in y..y + TILE {
                    let r = row * W + x..row * W + x + TILE;
                    self.now.grey[r.clone()].copy_from_slice(&self.room.grey[r.clone()]);
                    self.now.depth[r.clone()].copy_from_slice(&self.room.depth[r.clone()]);
                    self.now.who[r.clone()].copy_from_slice(&self.room.who[r]);
                }
            }
        }
        std::mem::swap(&mut self.touched, &mut self.was);
        self.touched.fill(false);
        self.next = MOVING;
    }

    /// The picture as dots, in the tiles that were drawn in now or last time. `changed`
    /// gets those in which a dot turned.
    pub fn finish(&mut self, changed: &mut Vec<usize>) {
        changed.clear();
        for i in 0..N {
            if (self.touched[i] || self.was[i]) && self.ink(i) {
                changed.push(i);
            }
        }
    }

    /// Greys as blue noise (no grid of rows and columns), or as the ordered pattern.
    /// What is drawn next is in the new dots.
    pub fn set_blue(&mut self, blue: bool) {
        let pattern = if blue {
            tusche::Pattern::blue(32, 1).clamped(8, 248)
        } else {
            tusche::Pattern::bayer4()
        };
        (self.steps, self.side) = (steps_of(&pattern), pattern.width());
    }

    /// Tile `i` as dots, with its lines. Returns whether a dot turned.
    fn ink(&mut self, i: usize) -> bool {
        let (x, y) = (i % COLS * TILE, i / COLS * TILE);
        let mut turned = 0u8;
        for row in y..y + TILE {
            let o = row * W + x;
            // Two dots right and two down; at the picture's edges, the dot itself.
            let right = if x + TILE + 2 <= W { o + 2 } else { o };
            let down = if row + 2 < H { o + 2 * W } else { o };
            let who = &self.now.who[o..o + TILE];
            let r = &self.now.who[right..right + TILE];
            let d = &self.now.who[down..down + TILE];
            let g = &self.now.grey[o..o + TILE];
            let out = &mut self.dots[o..o + TILE];
            let n = self.side;
            let steps = &self.steps[row % n * n..(row % n + 1) * n];
            for k in 0..TILE {
                let light = g[k] as u16 >= steps[(x + k) % n];
                let inside = (who[k] == r[k]) & (who[k] == d[k]);
                // A line is ink on the island and chalk where a figure is before the dark.
                let dark = (who[k] == VOID) | (r[k] == VOID) | (d[k] == VOID);
                let chalk = dark & (who[k].max(r[k]).max(d[k]) >= MOVING);
                let new = (((light & inside) | (!inside & chalk)) as u8).wrapping_neg();
                turned |= out[k] ^ new;
                out[k] = new;
            }
        }
        turned != 0
    }

    fn number(&mut self) -> u8 {
        let n = self.next;
        let last = if self.baking { SIGN - 1 } else { 255 };
        self.next = if n >= last {
            if self.baking {
                MARK + 1
            } else {
                MOVING
            }
        } else {
            n + 1
        };
        n
    }

    /// A row of dots. `plane`: a corner, and how the depth goes across and down from it.
    fn span(&mut self, y: usize, from: usize, to: usize, plane: Plane, grey: u8, how: How) {
        let (a, dx, dy) = plane;
        let unit = (1u32 << FRAC) as f32;
        let r = y * W + from..y * W + to;
        let greys = &mut self.now.grey[r.clone()];
        let who = &mut self.now.who[r.clone()];
        match how {
            How::Solid(n) => {
                let d = a.d + dx * (from as f32 + 0.5 - a.x) + dy * (y as f32 + 0.5 - a.y);
                let mut d = (d.clamp(0.0, 65_000.0) * unit) as i32;
                let ddx = (dx * unit) as i32;
                let depth = &mut self.now.depth[r];
                for ((g, w), z) in greys.iter_mut().zip(who).zip(depth) {
                    let here = (d >> FRAC) as u16;
                    if here >= *z {
                        *z = here;
                        *g = grey;
                        *w = n;
                    }
                    d = d.wrapping_add(ddx);
                }
            }
            How::Mark => {
                for (g, w) in greys.iter_mut().zip(who) {
                    if *w == FLOOR || *w == MARK {
                        *g = grey;
                        *w = MARK;
                    }
                }
            }
            How::Shade => {
                for (g, w) in greys.iter_mut().zip(who) {
                    if *w == FLOOR || *w == MARK {
                        *g = (*g).min(grey);
                    }
                }
            }
            How::Hole => {
                greys.fill(0);
                who.fill(VOID);
                self.now.depth[r].fill(0);
            }
            How::Edge(n) => {
                for (g, w) in greys.iter_mut().zip(who) {
                    if *w == VOID {
                        *g = grey;
                        *w = n;
                    }
                }
            }
        }
    }

    /// Fill any flat outline that lies at height `y`, also one with bays in it.
    fn flat(&mut self, pts: &[V2], y: f32, grey: u8, how: How) {
        if pts.len() < 3 {
            return;
        }
        let s: Vec<Dot3> = pts.iter().map(|p| self.cam.show(p.up(y))).collect();
        let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in &s {
            (x0, x1) = (x0.min(p.x), x1.max(p.x));
            (y0, y1) = (y0.min(p.y), y1.max(p.y));
        }
        if x1 < 0.0 || y1 < 0.0 || x0 >= W as f32 || y0 >= H as f32 {
            return;
        }
        // Its depth changes only down the screen.
        let (a, b) = (
            self.cam.show(v3(0.0, y, -4.0)),
            self.cam.show(v3(0.0, y, 4.0)),
        );
        let dy = (b.d - a.d) / (b.y - a.y);
        let mut at: Vec<f32> = Vec::new();
        let top = (y0 - 0.5).ceil().max(0.0) as usize;
        let end = (y1 - 0.5).ceil().clamp(0.0, H as f32) as usize;
        for row in top..end {
            let m = row as f32 + 0.5;
            at.clear();
            for k in 0..s.len() {
                let (p, q) = (s[k], s[(k + 1) % s.len()]);
                if (p.y > m) != (q.y > m) {
                    at.push(p.x + (m - p.y) / (q.y - p.y) * (q.x - p.x));
                }
            }
            at.sort_by(f32::total_cmp);
            for k in at.chunks_exact(2) {
                let from = (k[0] - 0.5).ceil().max(0.0) as usize;
                let to = (k[1] - 0.5).ceil().clamp(0.0, W as f32) as usize;
                if from < to {
                    self.span(row, from, to, (a, 0.0, dy), grey, how);
                }
            }
        }
        self.touch(x0, y0, x1, y1);
    }

    /// The floor is cut out along `pts`: nothing there but the edge of the thick paper.
    pub fn hole(&mut self, pts: &[V2], thick: f32) {
        self.flat(pts, 0.0, 0, How::Hole);
        let id = self.number();
        for k in 0..pts.len() {
            let (p, q) = (pts[k], pts[(k + 1) % pts.len()]);
            // Only the far edges are seen: the floor goes on behind them.
            let far = crate::isle::inside(pts, (p + q) * 0.5 - v2(0.0, 0.03));
            if far {
                let s =
                    [p.up(0.0), q.up(0.0), q.up(-thick), p.up(-thick)].map(|p| self.cam.show(p));
                self.fill(&s, 128, How::Edge(id));
            }
        }
    }

    /// The piece that was cut out, on its way down.
    pub fn piece(&mut self, pts: &[V2], y: f32) {
        let id = self.number();
        self.flat(pts, y, 236, How::Solid(id));
    }

    /// A part of the floor darker: what a line drawn is about to cut out.
    pub fn stain(&mut self, pts: &[V2], grey: u8) {
        self.flat(pts, 0.0, grey, How::Shade);
    }

    /// A shape of `n` sides on the floor, darker: something that shows through the paper.
    pub fn ghost(&mut self, mid: V2, r: f32, n: usize, face: f32, grey: u8) {
        let pts: Vec<V2> = (0..n)
            .map(|k| mid + V2::at_angle(face + k as f32 * std::f32::consts::TAU / n as f32) * r)
            .collect();
        self.flat(&pts, 0.0, grey, How::Shade);
    }

    /// Fill a convex outline.
    fn fill(&mut self, pts: &[Dot3], grey: u8, how: How) {
        let (mut x0, mut x1) = (f32::MAX, f32::MIN);
        let (mut y0, mut y1) = (f32::MAX, f32::MIN);
        for p in pts {
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
        }
        if x1 < 0.0 || y1 < 0.0 || x0 >= W as f32 || y0 >= H as f32 {
            return;
        }
        let top = ((y0 - 0.5).ceil().max(0.0)) as usize;
        let end = ((y1 - 0.5).ceil().clamp(0.0, H as f32)) as usize;
        if top >= end {
            return;
        }
        self.left[top..end].fill(f32::MAX);
        self.right[top..end].fill(f32::MIN);
        for k in 0..pts.len() {
            let (a, b) = (pts[k], pts[(k + 1) % pts.len()]);
            let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
            let from = ((a.y - 0.5).ceil().max(0.0)) as usize;
            let to = ((b.y - 0.5).ceil().clamp(0.0, H as f32)) as usize;
            if from >= to {
                continue;
            }
            let step = (b.x - a.x) / (b.y - a.y);
            let mut x = a.x + (from as f32 + 0.5 - a.y) * step;
            for y in from..to {
                self.left[y] = self.left[y].min(x);
                self.right[y] = self.right[y].max(x);
                x += step;
            }
        }
        // The plane of its depth, from the widest three corners.
        let a = pts[0];
        let mut best = (0.0f32, a, a);
        for k in 1..pts.len() - 1 {
            let (b, c) = (pts[k], pts[k + 1]);
            let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
            if area.abs() > best.0.abs() {
                best = (area, b, c);
            }
        }
        let (area, b, c) = best;
        let (dx, dy) = if area.abs() < 1.0 {
            (0.0, 0.0)
        } else {
            (
                ((b.d - a.d) * (c.y - a.y) - (c.d - a.d) * (b.y - a.y)) / area,
                ((c.d - a.d) * (b.x - a.x) - (b.d - a.d) * (c.x - a.x)) / area,
            )
        };
        for y in top..end {
            let from = ((self.left[y] - 0.5).ceil().max(0.0)) as usize;
            let to = ((self.right[y] - 0.5).ceil().clamp(0.0, W as f32)) as usize;
            if from < to {
                self.span(y, from, to, (a, dx, dy), grey, how);
            }
        }
        self.touch(x0, y0, x1, y1);
    }

    /// The tiles of this area were drawn in (and two dots left and up, where the lines
    /// around it are).
    fn touch(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let cell = |v: f32, most: usize| (v.max(0.0) as usize / TILE).min(most - 1);
        let (c0, c1) = (cell(x0 - 3.0, COLS), cell(x1 + 1.0, COLS));
        let (r0, r1) = (cell(y0 - 3.0, ROWS), cell(y1 + 1.0, ROWS));
        for r in r0..=r1 {
            self.touched[r * COLS + c0..=r * COLS + c1].fill(true);
        }
    }

    /// One flat face; `both`: seen from behind too.
    fn face(&mut self, pts: &[V3], paint: Paint, n: u8, both: bool) {
        let mut s = [Dot3::default(); 24];
        for (o, p) in s.iter_mut().zip(pts) {
            *o = self.cam.show(*p);
        }
        let s = &s[..pts.len().min(24)];
        let mut area = 0.0;
        for k in 0..s.len() {
            let (a, b) = (s[k], s[(k + 1) % s.len()]);
            area += a.x * b.y - b.x * a.y;
        }
        // Corners go round clockwise as seen from outside.
        if area <= 0.0 && !both {
            return;
        }
        let normal = (pts[2] - pts[0]).cross(pts[1] - pts[0]).unit();
        let normal = if area <= 0.0 { normal } else { normal * -1.0 };
        self.fill(s, shade(paint, normal), How::Solid(n));
    }

    /// A shape turned on a lathe: `n` sides around its axis, `(radius, height)` from the
    /// bottom to the top.
    pub fn lathe(&mut self, at: &Place, n: usize, profile: &[(f32, f32)], paint: Paint) {
        let id = self.number();
        let mut ring = [[V3::default(); 13]; 2];
        let n = n.min(12);
        let mut spokes = [(0.0f32, 0.0f32); 13];
        for (k, s) in spokes.iter_mut().enumerate().take(n + 1) {
            *s = ((k % n) as f32 * std::f32::consts::TAU / n as f32).sin_cos();
        }
        let set = |out: &mut [V3; 13], (r, y): (f32, f32)| {
            for k in 0..=n {
                out[k] = at.apply(v3(spokes[k].0 * r, y, spokes[k].1 * r));
            }
        };
        set(&mut ring[0], profile[0]);
        for (j, w) in profile.windows(2).enumerate() {
            let (lo, hi) = (j % 2, (j + 1) % 2);
            set(&mut ring[hi], w[1]);
            for k in 0..n {
                let (a, b) = (ring[lo][k], ring[lo][k + 1]);
                let (c, d) = (ring[hi][k + 1], ring[hi][k]);
                if w[1].0 < 0.001 {
                    self.face(&[a, b, d], paint, id, false);
                } else if w[0].0 < 0.001 {
                    self.face(&[d, a, c], paint, id, false);
                } else {
                    self.face(&[a, b, c, d], paint, id, false);
                }
            }
        }
        if profile[0].0 > 0.001 {
            // Its underside, for one that falls over.
            set(&mut ring[0], profile[0]);
            let mut low = ring[0];
            low[..n].reverse();
            self.face(&low[..n], paint, id, false);
            set(
                &mut ring[(profile.len() - 1) % 2],
                profile[profile.len() - 1],
            );
        }
        if profile[profile.len() - 1].0 > 0.001 {
            let top = ring[(profile.len() - 1) % 2];
            self.face(&top[..n], paint, id, false);
        }
    }

    /// A ball, `r` in size, standing on the place's middle.
    pub fn ball(&mut self, at: &Place, n: usize, r: f32, paint: Paint) {
        let p = [
            (0.0, -r),
            (0.70 * r, -0.71 * r),
            (r, 0.0),
            (0.70 * r, 0.71 * r),
            (0.0, r),
        ];
        self.lathe(at, n, &p, paint);
    }

    /// A box from one corner to the other. `lines`: ink on its edges.
    pub fn cuboid(&mut self, at: &Place, a: V3, b: V3, paint: Paint, lines: bool) {
        let mut id = self.number();
        let p = |x: bool, y: bool, z: bool| {
            at.apply(v3(
                if x { b.x } else { a.x },
                if y { b.y } else { a.y },
                if z { b.z } else { a.z },
            ))
        };
        const O: bool = false;
        const I: bool = true;
        let faces = [
            [p(O, I, O), p(O, I, I), p(I, I, I), p(I, I, O)],
            [p(O, O, O), p(O, I, O), p(I, I, O), p(I, O, O)],
            [p(I, O, I), p(I, I, I), p(O, I, I), p(O, O, I)],
            [p(O, O, I), p(O, I, I), p(O, I, O), p(O, O, O)],
            [p(I, O, O), p(I, I, O), p(I, I, I), p(I, O, I)],
            [p(O, O, I), p(O, O, O), p(I, O, O), p(I, O, I)],
        ];
        for f in faces {
            self.face(&f, paint, id, false);
            if lines {
                id = self.number();
            }
        }
    }

    /// A thin sheet, seen from both sides.
    pub fn sheet(&mut self, pts: &[V3], paint: Paint, id: Option<u8>) -> u8 {
        let id = id.unwrap_or_else(|| self.number());
        self.face(pts, paint, id, true);
        id
    }

    /// A square of the floor.
    pub fn floor(&mut self, pts: &[V3; 4], grey: u8) {
        let s = pts.map(|p| self.cam.show(p));
        self.fill(&s, grey, How::Solid(FLOOR));
    }

    fn round(&self, mid: V3, r: f32) -> [Dot3; 24] {
        let mut s = [Dot3::default(); 24];
        for (k, p) in s.iter_mut().enumerate() {
            let (a, b) = (k as f32 * std::f32::consts::TAU / 24.0).sin_cos();
            *p = self.cam.show(mid + v3(a * r, 0.0, b * r));
        }
        s
    }

    /// The shadow of something above the floor.
    pub fn shadow(&mut self, mid: V3, r: f32) {
        let s = self.round(mid, r);
        self.fill(&s, 104, How::Shade);
    }

    /// A round mark on the floor.
    pub fn disc(&mut self, mid: V3, r: f32, grey: u8) {
        if r > 0.02 {
            let s = self.round(mid, r);
            self.fill(&s, grey, How::Mark);
        }
    }

    /// A flat mark of any (convex) outline on the floor.
    pub fn mark(&mut self, pts: &[V3], grey: u8) {
        let mut s = [Dot3::default(); 24];
        for (o, p) in s.iter_mut().zip(pts) {
            *o = self.cam.show(*p);
        }
        self.fill(&s[..pts.len().min(24)], grey, How::Mark);
    }

    /// A ring on the floor from radius `r0` to `r1`.
    pub fn ring(&mut self, mid: V3, r0: f32, r1: f32, grey: u8) {
        let (a, b) = (self.round(mid, r0), self.round(mid, r1));
        for k in 0..24 {
            let j = (k + 1) % 24;
            self.fill(&[a[k], b[k], b[j], a[j]], grey, How::Mark);
        }
    }

    /// A rectangle over everything (screen dots).
    fn plate(&mut self, x: i32, y: i32, w: i32, h: i32, grey: u8, id: u8) {
        let (x0, y0) = (x.clamp(0, W as i32), y.clamp(0, H as i32));
        let (x1, y1) = ((x + w).clamp(0, W as i32), (y + h).clamp(0, H as i32));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for row in y0 as usize..y1 as usize {
            let r = row * W + x0 as usize..row * W + x1 as usize;
            self.now.grey[r.clone()].fill(grey);
            self.now.who[r.clone()].fill(id);
            self.now.depth[r].fill(u16::MAX);
        }
        self.touch(x0 as f32, y0 as f32, x1 as f32, y1 as f32);
    }

    /// Words on a plate, over everything, their middle at (`x`, `y`).
    pub fn sign(&mut self, s: &str, x: i32, y: i32, scale: i32, dark: bool) {
        let w = crate::text::width(s, scale) + 6 * scale;
        let h = (crate::text::CAP + 6) * scale;
        let x = (x - w / 2).clamp(4, (W as i32 - w - 4).max(4));
        let y = (y - h / 2).clamp(4, H as i32 - h - 4);
        let id = SIGN;
        let (plate, ink) = if dark { (0, 255) } else { (255, 0) };
        self.plate(x, y, w, h, plate, id);
        let mut gx = x + 3 * scale;
        for ch in s.chars() {
            for (row, bits) in tusche::font::GLYPHS[crate::text::index(ch)]
                .iter()
                .enumerate()
            {
                for col in 0..6 {
                    let bold = (*bits as u16) << 1 | *bits as u16;
                    if bold & (0x20 >> col) != 0 {
                        self.plate(
                            gx + col * scale,
                            y + (3 + row as i32) * scale,
                            scale,
                            scale,
                            ink,
                            id,
                        );
                    }
                }
            }
            gx += crate::text::ADVANCE * scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn island() -> Raster {
        let mut r = Raster::default();
        r.bake();
        r.floor(
            &[
                v3(-6.0, 0.0, -4.0),
                v3(-6.0, 0.0, 4.0),
                v3(6.0, 0.0, 4.0),
                v3(6.0, 0.0, -4.0),
            ],
            255,
        );
        r.baked();
        let mut c = Vec::new();
        r.begin();
        r.finish(&mut c);
        r
    }

    #[test]
    fn a_pen_is_over_the_place_it_shows() {
        let c = Camera::default();
        for p in [v2(0.0, 0.0), v2(-4.0, 5.5), v2(4.5, -6.0)] {
            let s = c.show(p.up(0.0));
            assert!((c.floor(s.x, s.y) - p).len() < 0.01);
        }
    }

    fn at(x: f32, y: f32) -> Place {
        Place::at(v3(x, y, 0.0))
    }

    #[test]
    fn a_figure_that_leaves_puts_every_dot_back() {
        let mut r = island();
        let empty = r.dots.clone();
        let mut c = Vec::new();
        r.begin();
        r.ball(&at(0.0, 1.0), 8, 0.7, GREY);
        r.shadow(v3(0.0, 0.0, 0.0), 0.7);
        r.disc(v3(2.0, 0.0, 0.0), 1.0, 0);
        r.finish(&mut c);
        assert!(!c.is_empty() && c.len() < N / 8, "{} tiles", c.len());
        assert_ne!(r.dots, empty);
        r.begin();
        r.finish(&mut c);
        assert_eq!(r.dots, empty);
        r.begin();
        r.finish(&mut c);
        assert!(c.is_empty(), "nothing moves: nothing to send");
    }

    #[test]
    fn a_figure_that_moves_a_little_turns_only_its_edges() {
        let mut r = island();
        let mut c = Vec::new();
        r.begin();
        r.ball(&at(0.0, 1.0), 8, 0.9, BLACK);
        r.finish(&mut c);
        let before = r.dots.clone();
        let black = before.iter().filter(|d| **d == 0).count();
        r.begin();
        r.ball(&at(0.05, 1.0), 8, 0.9, BLACK);
        r.finish(&mut c);
        let turned = r.dots.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert!(turned > 0 && turned * 20 < black, "{turned} of {black}");
    }

    #[test]
    fn near_covers_far_whatever_is_drawn_first() {
        let draw = |swap: bool| {
            let mut r = island();
            let mut c = Vec::new();
            r.begin();
            let mut two = [(0.0, INKY), (1.0, PAPER)];
            if swap {
                two.reverse();
            }
            for (z, p) in two {
                let a = Place::at(v3(0.0, 0.0, z));
                r.cuboid(&a, v3(-0.5, 0.0, -0.2), v3(0.5, 1.0, 0.2), p, false);
            }
            r.finish(&mut c);
            r.now.grey.clone()
        };
        assert!(draw(false) == draw(true));
    }

    #[test]
    fn all_is_drawn_inside_whatever_its_place() {
        let mut r = island();
        let mut c = Vec::new();
        r.begin();
        for x in [-30.0, -9.0, 9.0, 30.0] {
            for z in [-9.0, 0.0, 20.0] {
                r.ball(&Place::at(v3(x, 0.0, z)), 8, 2.0, STONE);
                r.disc(v3(x, 0.0, z), 3.0, 0);
            }
        }
        r.sign("FAR OFF", -50, 9000, 6, true);
        r.finish(&mut c);
    }
}
