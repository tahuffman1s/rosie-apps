//! The islands: sheets of thick paper, 10 squares by 13, that the knight can cut.
//!
//! A piece cut out is kept twice: as its outline, to draw, and in a fine grid of an eighth
//! of a square, to ask what is under somebody's feet.

use crate::math::{v2, V2};

pub const COLS: i32 = 10;
pub const ROWS: i32 = 13;
const FINE: i32 = 8;
const FC: i32 = COLS * FINE;
const FR: i32 = ROWS * FINE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Square {
    Void,
    Floor,
    Block,
}

/// Far rows first. `.` floor, `#` a block, a space nothing.
pub const ISLES: [[&str; ROWS as usize]; 7] = [
    [
        "  ......  ",
        " ........ ",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        " ........ ",
        "  ......  ",
    ],
    [
        " ........ ",
        "..........",
        "..#....#..",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "..#....#..",
        "..........",
        " ........ ",
    ],
    [
        "..........",
        "..........",
        "..........",
        "..........",
        "....  ....",
        "...    ...",
        "...    ...",
        "...    ...",
        "....  ....",
        "..........",
        "..........",
        "..........",
        "..........",
    ],
    [
        "....  ....",
        "..........",
        "..........",
        "..........",
        "  ......  ",
        "  ..##..  ",
        "  ......  ",
        "  ..##..  ",
        "  ......  ",
        "..........",
        "..........",
        "..........",
        "....  ....",
    ],
    [
        "...       ",
        ".....     ",
        "........  ",
        ".........#",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        "#.........",
        "  ........",
        "     .....",
        "       ...",
    ],
    [
        "..........",
        ".#......#.",
        "..........",
        "..........",
        "....##....",
        "..........",
        "..........",
        "..........",
        "....##....",
        "..........",
        "..........",
        ".#......#.",
        "..........",
    ],
    [
        "    ..    ",
        "   ....   ",
        "  ......  ",
        " ........ ",
        "..........",
        "..........",
        "..........",
        "..........",
        "..........",
        " ........ ",
        "  ......  ",
        "   ....   ",
        "    ..    ",
    ],
];

/// Where the great blot is fought: nothing in the way.
pub const ARENA: usize = 0;

#[derive(Clone)]
pub struct Isle {
    squares: Vec<Square>,
    /// The squares there were at first.
    was: Vec<bool>,
    /// Floor that is left, in eighths of a square.
    fine: Vec<bool>,
    /// How much there was.
    whole: usize,
    /// The outlines of the pieces cut out.
    pub holes: Vec<Vec<V2>>,
}

/// The area of an outline.
pub fn area(p: &[V2]) -> f32 {
    let mut a = 0.0;
    for k in 0..p.len() {
        let (p, q) = (p[k], p[(k + 1) % p.len()]);
        a += p.x * q.z - q.x * p.z;
    }
    a.abs() / 2.0
}

/// Whether `p` is inside an outline.
pub fn inside(o: &[V2], p: V2) -> bool {
    let mut is = false;
    for k in 0..o.len() {
        let (a, b) = (o[k], o[(k + 1) % o.len()]);
        if (a.z > p.z) != (b.z > p.z) && p.x < a.x + (p.z - a.z) / (b.z - a.z) * (b.x - a.x) {
            is = !is;
        }
    }
    is
}

/// Where two pieces of a line cross.
fn cross(a: V2, b: V2, c: V2, d: V2) -> Option<V2> {
    let (r, s) = (b - a, d - c);
    let k = r.x * s.z - r.z * s.x;
    if k.abs() < 1e-6 {
        return None;
    }
    let q = c - a;
    let t = (q.x * s.z - q.z * s.x) / k;
    let u = (q.x * r.z - q.z * r.x) / k;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| a + r * t)
}

/// A loop smaller than this is a wobble of the hand.
const LEAST: f32 = 0.7;
/// A line that ends this near to itself is taken as closed.
const NEARLY: f32 = 0.75;

/// The loops in a line, one after another.
pub fn loops(line: &[V2]) -> Vec<Vec<V2>> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut i = 1;
    while i < line.len() {
        let mut found = None;
        // The latest crossing first: the small loop, not the large one around it.
        for j in (from + 1..i.saturating_sub(1)).rev() {
            if let Some(x) = cross(line[i - 1], line[i], line[j - 1], line[j]) {
                let mut o = vec![x];
                o.extend(&line[j..i]);
                if area(&o) >= LEAST {
                    found = Some(o);
                    break;
                }
            }
        }
        if let Some(o) = found {
            out.push(o);
            from = i;
        }
        i += 1;
    }
    if let Some(end) = line.last() {
        // Not quite closed: from the nearest place far enough back along the line.
        let mut way = 0.0;
        let mut best = (NEARLY, None);
        for j in (from..line.len().saturating_sub(1)).rev() {
            way += (line[j + 1] - line[j]).len();
            let d = (line[j] - *end).len();
            if way > 3.0 && d < best.0 {
                best = (d, Some(j));
            }
        }
        if let (_, Some(j)) = best {
            let o = line[j..].to_vec();
            if area(&o) >= LEAST {
                out.push(o);
            }
        }
    }
    out
}

impl Isle {
    pub fn new(rows: &[&str; ROWS as usize]) -> Isle {
        let squares: Vec<Square> = rows
            .iter()
            .flat_map(|r| r.bytes())
            .map(|b| match b {
                b'.' => Square::Floor,
                b'#' => Square::Block,
                _ => Square::Void,
            })
            .collect();
        let fine: Vec<bool> = (0..FR * FC)
            .map(|i| {
                let (c, r) = (i % FC / FINE, i / FC / FINE);
                squares[(r * COLS + c) as usize] != Square::Void
            })
            .collect();
        Isle {
            whole: fine.iter().filter(|f| **f).count(),
            was: squares.iter().map(|q| *q != Square::Void).collect(),
            squares,
            fine,
            holes: Vec::new(),
        }
    }

    /// Whether there was a square here before anything was cut.
    pub fn uncut(&self, col: i32, row: i32) -> bool {
        (0..COLS).contains(&col)
            && (0..ROWS).contains(&row)
            && self.was[(row * COLS + col) as usize]
    }

    fn fine_mid(c: i32, r: i32) -> V2 {
        let f = FINE as f32;
        v2(
            (c as f32 + 0.5) / f - COLS as f32 / 2.0,
            ROWS as f32 / 2.0 - (r as f32 + 0.5) / f,
        )
    }

    /// A square as it is now; one that is mostly cut away is nothing.
    pub fn square(&self, col: i32, row: i32) -> Square {
        if !(0..COLS).contains(&col) || !(0..ROWS).contains(&row) {
            return Square::Void;
        }
        let q = self.squares[(row * COLS + col) as usize];
        if q == Square::Floor && !self.holes.is_empty() {
            let left = (0..FINE * FINE)
                .filter(|k| {
                    let (c, r) = (col * FINE + k % FINE, row * FINE + k / FINE);
                    self.fine[(r * FC + c) as usize]
                })
                .count();
            if left < 56 {
                return Square::Void;
            }
        }
        q
    }

    pub fn at(&self, p: V2) -> Square {
        let c = ((p.x + COLS as f32 / 2.0) * FINE as f32).floor() as i32;
        let r = ((ROWS as f32 / 2.0 - p.z) * FINE as f32).floor() as i32;
        if !(0..FC).contains(&c) || !(0..FR).contains(&r) || !self.fine[(r * FC + c) as usize] {
            return Square::Void;
        }
        self.squares[(r / FINE * COLS + c / FINE) as usize]
    }

    /// Whether something `r` wide touches a block at `p`.
    pub fn bumps(&self, p: V2, r: f32) -> bool {
        const E: [(f32, f32); 5] = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
        E.iter()
            .any(|(x, z)| self.at(p + v2(x * r, z * r)) == Square::Block)
    }

    /// The middle of a square.
    pub fn mid(col: i32, row: i32) -> V2 {
        v2(
            col as f32 + 0.5 - COLS as f32 / 2.0,
            ROWS as f32 / 2.0 - row as f32 - 0.5,
        )
    }

    /// The middle of the free square nearest to `p`.
    pub fn nearest(&self, p: V2) -> V2 {
        let mut best = (f32::MAX, None);
        for row in 0..ROWS {
            for col in 0..COLS {
                let m = Isle::mid(col, row);
                let d = (m - p).len();
                if d < best.0 && self.square(col, row) == Square::Floor {
                    best = (d, Some(m));
                }
            }
        }
        best.1.unwrap_or_else(|| self.foothold(p))
    }

    /// The nearest bit of floor to `p`, however small.
    pub fn foothold(&self, p: V2) -> V2 {
        let mut best = (f32::MAX, p);
        for i in 0..FC * FR {
            let m = Isle::fine_mid(i % FC, i / FC);
            let d = (m - p).len();
            if d < best.0 && self.at(m) == Square::Floor {
                best = (d, m);
            }
        }
        best.1
    }

    /// Whether the straight way between two places is over free floor.
    pub fn clear(&self, a: V2, b: V2) -> bool {
        let d = b - a;
        let n = (d.len() / 0.25).ceil().max(1.0);
        let side = v2(d.z, -d.x).unit() * 0.3;
        (1..n as i32).all(|k| {
            let p = a + d * (k as f32 / n);
            self.at(p + side) == Square::Floor && self.at(p - side) == Square::Floor
        })
    }

    /// Which way to walk from `a` to `b`: straight if it can, else square by square
    /// around what is between them.
    pub fn way(&self, a: V2, b: V2) -> V2 {
        if self.clear(a, b) {
            return (b - a).unit();
        }
        let index = |p: V2| {
            let p = self.nearest(p);
            let c = (p.x + COLS as f32 / 2.0).floor() as i32;
            let r = (ROWS as f32 / 2.0 - p.z).floor() as i32;
            (r * COLS + c) as usize
        };
        const N: usize = (COLS * ROWS) as usize;
        let mut free = [false; N];
        for (i, f) in free.iter_mut().enumerate() {
            *f = self.square(i as i32 % COLS, i as i32 / COLS) == Square::Floor;
        }
        let (from, to) = (index(a), index(b));
        // Outward from the goal until the start is reached.
        let mut seen = [false; N];
        let mut list = [0usize; N];
        let mut n = 1;
        list[0] = to;
        seen[to] = true;
        let mut k = 0;
        while k < n {
            let at = list[k];
            k += 1;
            let (c, r) = (at as i32 % COLS, at as i32 / COLS);
            for (x, y) in [(c + 1, r), (c - 1, r), (c, r + 1), (c, r - 1)] {
                if !(0..COLS).contains(&x) || !(0..ROWS).contains(&y) {
                    continue;
                }
                let j = (y * COLS + x) as usize;
                if j == from {
                    return (Isle::mid(c, r) - a).unit();
                }
                if free[j] && !seen[j] {
                    seen[j] = true;
                    list[n] = j;
                    n += 1;
                }
            }
        }
        (b - a).unit()
    }

    /// Slide something `r` wide by `by`; it goes along what it cannot go through.
    /// `edges`: it does not step off the island either.
    pub fn slide(&self, p: V2, by: V2, r: f32, edges: bool) -> V2 {
        let free = |q: V2| !self.bumps(q, r) && !(edges && self.at(q) == Square::Void);
        // One that stands in a block or nowhere may leave it.
        if !free(p) {
            return p + by;
        }
        let mut p = p;
        let n = (by.len() / 0.3).ceil().max(1.0);
        let step = by * (1.0 / n);
        for _ in 0..n as i32 {
            for d in [v2(step.x, 0.0), v2(0.0, step.z)] {
                if free(p + d) {
                    p = p + d;
                }
            }
        }
        p
    }

    /// Cut a piece out. `false`: too little would be left to stand on, and it holds.
    pub fn cut(&mut self, outline: &[V2]) -> bool {
        let mut new = self.fine.clone();
        for i in 0..FC * FR {
            if new[i as usize] && inside(outline, Isle::fine_mid(i % FC, i / FC)) {
                new[i as usize] = false;
            }
        }
        if new.iter().filter(|f| **f).count() * 5 < self.whole * 2 {
            return false;
        }
        self.fine = new;
        // A block goes with the floor under its middle; what is left of one that stays
        // is made whole again, or it would hang in the air.
        for row in 0..ROWS {
            for col in 0..COLS {
                let i = (row * COLS + col) as usize;
                if self.squares[i] == Square::Block {
                    let gone = inside(outline, Isle::mid(col, row));
                    self.squares[i] = if gone { Square::Void } else { Square::Block };
                    for k in 0..FINE * FINE {
                        let (c, r) = (col * FINE + k % FINE, row * FINE + k / FINE);
                        self.fine[(r * FC + c) as usize] = !gone;
                    }
                }
            }
        }
        self.holes.push(outline.to_vec());
        true
    }

    /// The other side of the sheet: left is right.
    pub fn turn(&mut self) {
        for r in self.squares.chunks_mut(COLS as usize) {
            r.reverse();
        }
        for r in self.was.chunks_mut(COLS as usize) {
            r.reverse();
        }
        for r in self.fine.chunks_mut(FC as usize) {
            r.reverse();
        }
        for p in self.holes.iter_mut().flatten() {
            p.x = -p.x;
        }
    }

    #[cfg(test)]
    pub fn all() -> impl Iterator<Item = Isle> {
        ISLES.iter().map(Isle::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(at: V2, r: f32, part: f32) -> Vec<V2> {
        (0..=24)
            .map(|k| at + V2::at_angle(k as f32 / 24.0 * part * std::f32::consts::TAU) * r)
            .collect()
    }

    #[test]
    fn every_island_can_be_walked_from_end_to_end() {
        for (n, isle) in Isle::all().enumerate() {
            assert!(ISLES[n].iter().all(|r| r.len() == COLS as usize), "{n}");
            for (a, b) in [
                ((-4.5, 6.0), (4.5, -6.0)),
                ((0.0, 6.0), (0.0, -6.0)),
                ((-4.5, 0.0), (4.5, 0.0)),
            ] {
                let (mut p, b) = (isle.nearest(v2(a.0, a.1)), isle.nearest(v2(b.0, b.1)));
                for _ in 0..400 {
                    p = isle.slide(p, isle.way(p, b) * 0.08, 0.3, true);
                }
                assert!(
                    (p - b).len() < 0.6,
                    "island {n}: stuck at {p:?} on the way to {b:?}"
                );
            }
        }
    }

    #[test]
    fn a_loop_is_a_line_that_meets_itself_or_nearly() {
        assert!(loops(&[v2(0.0, 0.0), v2(3.0, 0.0), v2(3.0, 3.0)]).is_empty());
        for part in [1.0, 0.93, 1.1] {
            let l = loops(&ring(V2::default(), 1.5, part));
            assert_eq!(l.len(), 1, "{part}");
            assert!((5.0..7.6).contains(&area(&l[0])), "{}", area(&l[0]));
        }
        assert!(loops(&ring(V2::default(), 1.5, 0.7)).is_empty());
        // Two in one line, and a tail before them.
        let mut two = vec![v2(-6.0, 0.0), v2(-3.0, 1.0)];
        two.extend(ring(v2(-3.0, 0.0), 1.0, 1.1));
        two.extend(ring(v2(2.0, 0.0), 1.0, 1.1));
        assert_eq!(loops(&two).len(), 2);
    }

    #[test]
    fn a_piece_cut_out_is_gone_on_both_sides() {
        let mut i = Isle::new(&ISLES[0]);
        assert!(i.cut(&ring(v2(2.0, 1.0), 1.4, 1.0)));
        assert_eq!(i.at(v2(2.0, 1.0)), Square::Void);
        assert_eq!(i.at(v2(-2.0, 1.0)), Square::Floor);
        i.turn();
        assert_eq!(i.at(v2(-2.0, 1.0)), Square::Void);
        assert_eq!(i.at(v2(2.0, 1.0)), Square::Floor);
        assert_eq!(i.at(i.foothold(v2(-2.0, 1.0))), Square::Floor);
    }

    #[test]
    fn a_block_falls_with_its_floor_and_there_is_always_somewhere_to_stand() {
        let mut i = Isle::new(&ISLES[1]);
        let m = Isle::mid(2, 2);
        assert_eq!(i.at(m), Square::Block);
        assert!(i.cut(&ring(m, 1.2, 1.0)));
        assert_eq!(i.at(m), Square::Void);
        assert!(
            !i.cut(&ring(V2::default(), 9.0, 1.0)),
            "not the whole island"
        );
        assert_eq!(i.at(v2(0.0, 0.0)), Square::Floor);
    }
}
