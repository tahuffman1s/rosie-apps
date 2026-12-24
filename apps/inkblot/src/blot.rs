//! Ink blots: puzzles made by the app, each the same left and right like ink on a folded
//! sheet, and what the app sees in them.

use std::io::Read;

use crate::grid::{Picture, MAX_SIZE};
use crate::solve::solvable;

/// xorshift64*: small, and the same numbers for the same seed on every reader.
pub struct Rng(u64);

impl Rng {
    pub fn seeded(seed: u64) -> Rng {
        // Spread small seeds (day numbers) over all bits.
        Rng(seed
            .wrapping_add(1)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// In `0..n`. (The bias of the remainder is far below anything a game shows.)
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 16) as usize % n.max(1)
    }
}

/// A seed no one has seen.
pub fn fresh_seed() -> u64 {
    let mut b = [0u8; 8];
    let os = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    if os {
        u64::from_le_bytes(b)
    } else {
        t
    }
}

/// The seed of the blot of the day (days since 1970-01-01).
pub fn day_seed(day: i64) -> u64 {
    day as u64 ^ 0xB107_0000_0000
}

/// The blot of a seed. A release that changes this changes the blots of the days after it.
pub fn blot(seed: u64) -> Picture {
    let mut rng = Rng::seeded(seed);
    loop {
        let p = spill(&mut rng);
        if good(&p) && solvable(&p) {
            return p;
        }
    }
}

/// Ink at random on one half, soaked once into its surroundings, folded over.
fn spill(rng: &mut Rng) -> Picture {
    const N: usize = MAX_SIZE;
    const HALF: usize = N / 2;
    let mut wet = [[false; HALF]; N];
    for (y, row) in wet.iter_mut().enumerate() {
        for (x, w) in row.iter_mut().enumerate() {
            // More ink near the fold and away from the top and bottom edge.
            let edge = usize::from(x == 0) + usize::from(y == 0 || y == N - 1);
            *w = rng.below(100) < 62 - 16 * edge;
        }
    }
    let at = |x: isize, y: isize| -> bool {
        // Across the fold is the square itself mirrored.
        let x = if x >= HALF as isize {
            2 * HALF as isize - 1 - x
        } else {
            x
        };
        x >= 0 && (0..N as isize).contains(&y) && wet[y as usize][x as usize]
    };
    let mut black = vec![false; N * N];
    for y in 0..N {
        for x in 0..HALF {
            let (xi, yi) = (x as isize, y as isize);
            let around = [(0, -1), (0, 1), (-1, 0), (1, 0)]
                .iter()
                .filter(|(dx, dy)| at(xi + dx, yi + dy))
                .count();
            let on = if at(xi, yi) { around >= 1 } else { around >= 4 };
            black[y * N + x] = on;
            black[y * N + N - 1 - x] = on;
        }
    }
    Picture { size: N, black }
}

/// Neither a speck nor a flood, and no line that is given away empty.
fn good(p: &Picture) -> bool {
    let n = p.black.iter().filter(|b| **b).count();
    (42..=68).contains(&n) && crate::grid::Line::all(p.size).all(|l| !p.clue(l).is_empty())
}

const WHO: [&str; 16] = [
    "Two herons",
    "A pair of bears",
    "Twin librarians",
    "Two moths",
    "A committee of owls",
    "Two old generals",
    "A pair of teapots",
    "Two beetles",
    "Identical uncles",
    "Two foxes",
    "A brace of dragons",
    "Two snails",
    "Mirrored giraffes",
    "Two sleepy cats",
    "A pair of ghosts",
    "Two chefs",
];
const WHAT: [&str; 16] = [
    "sharing one umbrella",
    "arguing over a map",
    "dancing, badly",
    "guarding a sandwich",
    "reading the same page",
    "waiting for the kettle",
    "bowing to each other",
    "pretending not to know each other",
    "holding up the moon",
    "playing chess without a board",
    "carrying a very long sofa",
    "telling the same joke",
    "lost in the fog",
    "admiring a hat",
    "about to sneeze",
    "keeping a secret",
];

/// What the app sees in the blot of `seed`: "Two herons sharing one umbrella".
pub fn reading(seed: u64) -> String {
    let mut rng = Rng::seeded(seed ^ 0x5EE5);
    // The first numbers of close seeds are close too.
    rng.next();
    format!(
        "{} {}",
        WHO[rng.below(WHO.len())],
        WHAT[rng.below(WHAT.len())]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_year_of_blots_is_solvable_folded_and_never_the_same() {
        let mut seen = std::collections::HashSet::new();
        let mut readings = std::collections::HashSet::new();
        for day in 20_800..20_800 + 366 {
            let p = blot(day_seed(day));
            assert!(solvable(&p) && good(&p));
            for row in p.black.chunks(p.size) {
                assert!(row.iter().eq(row.iter().rev()));
            }
            assert!(seen.insert(p.black));
            readings.insert(reading(day_seed(day)));
        }
        assert!(readings.len() > 150, "{}", readings.len());
    }

    #[test]
    fn the_blot_of_a_day_is_the_same_everywhere() {
        let p = blot(day_seed(20_799));
        let rows: Vec<String> = p
            .black
            .chunks(p.size)
            .map(|r| r.iter().map(|b| if *b { '#' } else { '.' }).collect())
            .collect();
        assert_eq!(rows.join("/"), "#........#/####..####/##########/###....###/##########/.###..###./...####.../...####.../.########./..######..");
    }
}
