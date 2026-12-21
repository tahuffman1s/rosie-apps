//! The islands: 15 by 10 squares of floor, blocks and nothing.

use crate::math::{v2, V2};

pub const COLS: i32 = 15;
pub const ROWS: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Square {
    Void,
    Floor,
    Block,
}

pub struct Isle {
    pub rows: [&'static str; ROWS as usize],
}

/// Far rows first. `.` floor, `#` a block, a space nothing.
pub const ISLES: [Isle; 8] = [
    Isle {
        rows: [
            "  ...........  ",
            " ............. ",
            "...............",
            "...............",
            "...............",
            "...............",
            "...............",
            "...............",
            " ............. ",
            "  ...........  ",
        ],
    },
    Isle {
        rows: [
            " ............. ",
            "...............",
            "..#.........#..",
            "...............",
            "...............",
            "...............",
            "...............",
            "..#.........#..",
            "...............",
            " ............. ",
        ],
    },
    Isle {
        rows: [
            "......   ......",
            ".......  ......",
            "...............",
            "...............",
            "  ...........  ",
            "  ...........  ",
            "...............",
            "...............",
            "......  .......",
            "......   ......",
        ],
    },
    Isle {
        rows: [
            "   .........   ",
            " ............. ",
            "...............",
            "......   ......",
            ".....     .....",
            ".....     .....",
            "......   ......",
            "...............",
            " ............. ",
            "   .........   ",
        ],
    },
    Isle {
        rows: [
            "...............",
            "...............",
            "...##.....##...",
            "...#.......#...",
            "...............",
            "...............",
            "...#.......#...",
            "...##.....##...",
            "...............",
            "...............",
        ],
    },
    Isle {
        rows: [
            "....  ...  ....",
            "...............",
            "...............",
            "  ...........  ",
            "  ....###....  ",
            "  ...........  ",
            "  ...........  ",
            "...............",
            "...............",
            "....  ...  ....",
        ],
    },
    Isle {
        rows: [
            "       .       ",
            "     .....     ",
            "   .........   ",
            " ............. ",
            "...............",
            "...............",
            " ............. ",
            "   .........   ",
            "     .....     ",
            "       .       ",
        ],
    },
    Isle {
        rows: [
            "...............",
            "...............",
            "..  .......  ..",
            "..  .......  ..",
            ".......#.......",
            ".......#.......",
            "..  .......  ..",
            "..  .......  ..",
            "...............",
            "...............",
        ],
    },
];

/// Where a floor's great blot is fought: nothing in the way.
pub const ARENA: usize = 0;

impl Isle {
    pub fn square(&self, col: i32, row: i32) -> Square {
        if !(0..COLS).contains(&col) || !(0..ROWS).contains(&row) {
            return Square::Void;
        }
        match self.rows[row as usize].as_bytes()[col as usize] {
            b'.' => Square::Floor,
            b'#' => Square::Block,
            _ => Square::Void,
        }
    }

    pub fn at(&self, p: V2) -> Square {
        self.square(
            (p.x + COLS as f32 / 2.0).floor() as i32,
            (ROWS as f32 / 2.0 - p.z).floor() as i32,
        )
    }

    /// Whether something `r` wide touches a square of kind `what` at `p`.
    pub fn touches(&self, p: V2, r: f32, what: Square) -> bool {
        const E: [(f32, f32); 9] = [
            (0.0, 0.0),
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (0.7, 0.7),
            (-0.7, 0.7),
            (0.7, -0.7),
            (-0.7, -0.7),
        ];
        E.iter().any(|(x, z)| self.at(p + v2(x * r, z * r)) == what)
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
        let mut best = (f32::MAX, V2::default());
        for row in 0..ROWS {
            for col in 0..COLS {
                let m = Isle::mid(col, row);
                let d = (m - p).len();
                if d < best.0 && self.square(col, row) == Square::Floor {
                    best = (d, m);
                }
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
            let p = if self.at(p) == Square::Floor {
                p
            } else {
                self.nearest(p)
            };
            let c = (p.x + COLS as f32 / 2.0).floor() as i32;
            let r = (ROWS as f32 / 2.0 - p.z).floor() as i32;
            (r * COLS + c) as usize
        };
        const N: usize = (COLS * ROWS) as usize;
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
                if self.square(x, y) != Square::Floor {
                    continue;
                }
                let j = (y * COLS + x) as usize;
                if j == from {
                    return (Isle::mid(c, r) - a).unit();
                }
                if !seen[j] {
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
        let free =
            |q: V2| !self.touches(q, r, Square::Block) && !(edges && self.at(q) == Square::Void);
        let mut p = p;
        // In steps no longer than a third of a square, or a dash went through a block.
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_island_is_whole_and_in_one_piece() {
        for (n, isle) in ISLES.iter().enumerate() {
            assert!(isle.rows.iter().all(|r| r.len() == COLS as usize), "{n}");
            let all: Vec<(i32, i32)> = (0..ROWS)
                .flat_map(|r| (0..COLS).map(move |c| (c, r)))
                .filter(|(c, r)| isle.square(*c, *r) == Square::Floor)
                .collect();
            let mut seen = vec![all[0]];
            let mut k = 0;
            while k < seen.len() {
                let (c, r) = seen[k];
                k += 1;
                for q in [(c + 1, r), (c - 1, r), (c, r + 1), (c, r - 1)] {
                    if isle.square(q.0, q.1) == Square::Floor && !seen.contains(&q) {
                        seen.push(q);
                    }
                }
            }
            assert_eq!(seen.len(), all.len(), "island {n} is in pieces");
        }
    }

    #[test]
    fn the_way_leads_around_everything() {
        for (n, isle) in ISLES.iter().enumerate() {
            for (a, b) in [
                ((-7.0, 4.5), (7.0, -4.5)),
                ((0.0, 4.5), (0.0, -4.5)),
                ((-7.0, 0.5), (7.0, 0.5)),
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
    fn blocks_stop_and_edges_hold() {
        let i = &ISLES[1];
        // The block in the second row of squares from the left.
        let m = Isle::mid(2, 2);
        let p = i.slide(m + v2(-1.5, 0.0), v2(3.0, 0.0), 0.3, true);
        assert!(p.x < m.x - 0.7, "{p:?}");
        let p = i.slide(v2(0.0, 0.0), v2(20.0, 0.0), 0.3, true);
        assert_eq!(i.at(p), Square::Floor);
    }
}
