//! Solving as a patient player does: one line at a time, never guessing. A puzzle this solves
//! has exactly one solution; every puzzle of the app is one of those. Hints come from the same
//! reasoning.

use crate::grid::{Bits, Board, Line, Mark, Picture};

/// What one line tells by itself: the squares that are black, and those that are white, in
/// every way to place `clue` that agrees with what is known. `None` if there is no such way.
pub fn deduce(clue: &[u8], size: usize, black: Bits, white: Bits) -> Option<(Bits, Bits)> {
    struct Search {
        size: usize,
        black: Bits,
        white: Bits,
        always: Bits,
        ever: Bits,
        found: bool,
    }
    impl Search {
        fn place(&mut self, clue: &[u8], from: usize, line: Bits) {
            let Some((n, rest)) = clue.split_first() else {
                if self.black & !line == 0 {
                    self.always &= line;
                    self.ever |= line;
                    self.found = true;
                }
                return;
            };
            let n = *n as usize;
            // The room the runs after this one need, each with a gap before it.
            let after: usize = rest.iter().map(|r| *r as usize + 1).sum();
            for at in from..(self.size + 1).saturating_sub(n + after) {
                let run = ((1 << n) - 1) << at;
                // A known black square was passed over: moving on cannot cover it any more.
                if self.black & ((1 << at) - 1) & !line & !((1 << from) - 1) != 0 {
                    break;
                }
                if run & self.white == 0 {
                    self.place(rest, at + n + 1, line | run);
                }
            }
        }
    }
    let all: Bits = (1 << size) - 1;
    let mut s = Search {
        size,
        black,
        white,
        always: all,
        ever: 0,
        found: false,
    };
    s.place(clue, 0, 0);
    s.found.then_some((s.always, all & !s.ever))
}

/// A line of the board that tells something not marked yet: the line, new black squares, new
/// white squares. Lines with something to fill come first, those that only want their last
/// squares crossed out last.
pub fn next_step(p: &Picture, b: &Board) -> Option<(Line, Bits, Bits)> {
    let rank = |(l, black, _): &(Line, Bits, Bits)| match (*black != 0, b.meets(*l, &p.clue(*l))) {
        (true, _) => 0,
        (false, false) => 1,
        (false, true) => 2,
    };
    Line::all(p.size)
        .filter_map(|l| {
            let (black, white) = (b.bits(l, Mark::Black), b.bits(l, Mark::Cross));
            let (nb, nw) = deduce(&p.clue(l), p.size, black, white)?;
            Some((l, nb & !black, nw & !white))
        })
        .filter(|(_, nb, nw)| nb | nw != 0)
        .min_by_key(rank)
}

/// Whether the picture can be found from its clues without guessing.
pub fn solvable(p: &Picture) -> bool {
    let clues: Vec<(Line, Vec<u8>)> = Line::all(p.size).map(|l| (l, p.clue(l))).collect();
    let mut b = Board::new(p.size);
    loop {
        let mut moved = false;
        for (l, clue) in &clues {
            let (black, white) = (b.bits(*l, Mark::Black), b.bits(*l, Mark::Cross));
            let Some((nb, nw)) = deduce(clue, p.size, black, white) else {
                return false;
            };
            if (nb, nw) != (black, white) {
                b.put(*l, nb, Mark::Black);
                b.put(*l, nw, Mark::Cross);
                moved = true;
            }
        }
        if !moved {
            return b.marks.iter().all(|m| *m != Mark::None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`deduce`] by trying all lines there are.
    fn by_force(clue: &[u8], size: usize, black: Bits, white: Bits) -> Option<(Bits, Bits)> {
        let all: Bits = (1 << size) - 1;
        let fits = |l: &Bits| {
            let text: String = (0..size)
                .map(|i| if l >> i & 1 == 1 { '#' } else { '.' })
                .collect();
            let runs: Vec<u8> = text
                .split('.')
                .filter(|r| !r.is_empty())
                .map(|r| r.len() as u8)
                .collect();
            runs == clue && black & !l == 0 && white & l == 0
        };
        (0..=all).filter(fits).fold(None, |acc, l| {
            let (a, w) = acc.unwrap_or((all, all));
            Some((a & l, w & !l))
        })
    }

    #[test]
    fn a_line_tells_what_trying_everything_tells() {
        let clues: [&[u8]; 7] = [&[], &[1], &[6], &[2, 2], &[1, 1, 1], &[3, 1], &[1, 3]];
        for clue in clues {
            for black in 0..64 {
                for white in (0..64).filter(|w| w & black == 0) {
                    assert_eq!(
                        deduce(clue, 6, black, white),
                        by_force(clue, 6, black, white),
                        "{clue:?} {black:06b} {white:06b}"
                    );
                }
            }
        }
        assert_eq!(deduce(&[8], 10, 0, 0), Some((0b0011111100, 0)));
    }

    #[test]
    fn a_puzzle_with_two_solutions_is_not_solvable() {
        assert!(!solvable(&Picture::parse(["#.", ".#"]).unwrap()));
        assert!(solvable(&Picture::parse(["##", ".#"]).unwrap()));
    }

    #[test]
    fn steps_lead_to_the_solution() {
        for (_, p) in crate::puzzles::all() {
            let mut b = Board::new(p.size);
            let mut steps = 0;
            while !b.solves(p) {
                let (l, black, white) = next_step(p, &b).expect("a step");
                b.put(l, black, Mark::Black);
                b.put(l, white, Mark::Cross);
                steps += 1;
                assert!(steps < 200);
            }
        }
    }
}
