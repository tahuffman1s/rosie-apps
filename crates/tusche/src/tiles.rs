//! The picture cut into tiles, and changed tiles as few rectangles.
//!
//! A tile is the unit that goes to the panel. Tiles are numbered row by row:
//! `row * cols + col`.

#[allow(unused_imports)]
use crate::prelude::*;

/// How many tiles a picture is cut into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    pub const fn new(cols: usize, rows: usize) -> Grid {
        Grid { cols, rows }
    }

    pub const fn len(&self) -> usize {
        self.cols * self.rows
    }

    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Tiles `col .. col + cols`, `row .. row + rows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub col: usize,
    pub row: usize,
    pub cols: usize,
    pub rows: usize,
}

impl Cells {
    pub fn one(i: usize, grid: Grid) -> Cells {
        Cells {
            col: i % grid.cols,
            row: i / grid.cols,
            cols: 1,
            rows: 1,
        }
    }

    pub fn area(&self) -> usize {
        self.cols * self.rows
    }

    /// The least rectangle of tiles that holds both.
    pub fn join(&self, o: &Cells) -> Cells {
        let (c0, r0) = (self.col.min(o.col), self.row.min(o.row));
        let (c1, r1) = (
            (self.col + self.cols).max(o.col + o.cols),
            (self.row + self.rows).max(o.row + o.rows),
        );
        Cells {
            col: c0,
            row: r0,
            cols: c1 - c0,
            rows: r1 - r0,
        }
    }

    pub fn holds(&self, col: usize, row: usize) -> bool {
        col >= self.col
            && col < self.col + self.cols
            && row >= self.row
            && row < self.row + self.rows
    }

    /// Its tiles, by number.
    pub fn tiles(&self, grid: Grid) -> impl Iterator<Item = usize> + '_ {
        (self.row..self.row + self.rows)
            .flat_map(move |r| (self.col..self.col + self.cols).map(move |c| r * grid.cols + c))
    }
}

/// How marked tiles are first gathered into rectangles, before the two whose joining
/// takes in the least are joined until they are few enough.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    /// Rectangles that hold nothing else: runs of a row, joined with the same run in the
    /// rows below.
    Runs,
    /// One rectangle around each piece (tiles that touch, at a side or a corner).
    Pieces,
}

/// The marked tiles in pieces that touch, at a side or a corner.
pub fn pieces(mask: &[bool], grid: Grid) -> Vec<Vec<usize>> {
    let (cols, rows) = (grid.cols as i32, grid.rows as i32);
    let mut seen = vec![false; mask.len()];
    let mut out = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut piece = vec![start];
        let mut k = 0;
        while k < piece.len() {
            let (col, row) = ((piece[k] % grid.cols) as i32, (piece[k] / grid.cols) as i32);
            k += 1;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (c, r) = (col + dx, row + dy);
                    if c < 0 || r < 0 || c >= cols || r >= rows {
                        continue;
                    }
                    let j = (r * cols + c) as usize;
                    if mask[j] && !seen[j] {
                        seen[j] = true;
                        piece.push(j);
                    }
                }
            }
        }
        out.push(piece);
    }
    out
}

/// The marked tiles as rectangles that hold nothing else.
pub fn exact(mask: &[bool], grid: Grid) -> Vec<Cells> {
    let mut out: Vec<Cells> = Vec::new();
    for row in 0..grid.rows {
        let mut col = 0;
        while col < grid.cols {
            if !mask[row * grid.cols + col] {
                col += 1;
                continue;
            }
            let start = col;
            while col < grid.cols && mask[row * grid.cols + col] {
                col += 1;
            }
            match out
                .iter_mut()
                .find(|c| c.col == start && c.cols == col - start && c.row + c.rows == row)
            {
                Some(c) => c.rows += 1,
                None => out.push(Cells {
                    col: start,
                    row,
                    cols: col - start,
                    rows: 1,
                }),
            }
        }
    }
    out
}

/// Rectangles joined, the two whose joining takes in the least first, until there are at
/// most `max` (at least one). They may then take in tiles that were not marked: a panel
/// drives only the dots that change.
pub fn merge(mut v: Vec<Cells>, max: usize) -> Vec<Cells> {
    while v.len() > max.max(1) {
        let mut best = (usize::MAX, 0, 1);
        for i in 0..v.len() {
            for j in i + 1..v.len() {
                // Tiles the joined rectangle takes in that neither held (they may overlap).
                let extra = v[i]
                    .join(&v[j])
                    .area()
                    .saturating_sub(v[i].area() + v[j].area());
                if extra < best.0 {
                    best = (extra, i, j);
                }
            }
        }
        let (_, i, j) = best;
        let joined = v[i].join(&v[j]);
        v.swap_remove(j);
        v[i] = joined;
    }
    v
}

/// The marked tiles in at most `max` rectangles.
pub fn rects_of(mask: &[bool], grid: Grid, max: usize, join: Join) -> Vec<Cells> {
    let v = match join {
        Join::Runs => exact(mask, grid),
        Join::Pieces => pieces(mask, grid)
            .iter()
            .map(|p| {
                p.iter()
                    .fold(Cells::one(p[0], grid), |a, &i| a.join(&Cells::one(i, grid)))
            })
            .collect(),
    };
    merge(v, max)
}

/// These tiles (by number) in at most `max` rectangles.
pub fn rects(tiles: &[usize], grid: Grid, max: usize, join: Join) -> Vec<Cells> {
    let mut mask = vec![false; grid.len()];
    tiles.iter().for_each(|&i| mask[i] = true);
    rects_of(&mask, grid, max, join)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_cover_every_tile_and_exact_ones_nothing_else() {
        let grid = Grid::new(40, 25);
        let tiles: Vec<usize> = (0..grid.len()).filter(|i| i % 7 == 0).collect();
        for join in [Join::Runs, Join::Pieces] {
            let r = rects(&tiles, grid, 6, join);
            assert!(r.len() <= 6);
            for &i in &tiles {
                assert!(r.iter().any(|x| x.holds(i % grid.cols, i / grid.cols)));
            }
        }
        let mut mask = vec![false; grid.len()];
        tiles.iter().for_each(|&i| mask[i] = true);
        let held: usize = exact(&mask, grid).iter().map(Cells::area).sum();
        assert_eq!(held, tiles.len());
    }

    #[test]
    fn tiles_that_touch_are_one_piece() {
        let grid = Grid::new(10, 10);
        let mut mask = vec![false; 100];
        for i in [0, 11, 22, 55, 99] {
            mask[i] = true;
        }
        let p = pieces(&mask, grid);
        assert_eq!(p, vec![vec![0, 11, 22], vec![55], vec![99]]);
    }
}
