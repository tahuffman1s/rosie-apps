//! A picture of black and white squares, its clues, and the board a player marks.

/// Largest side of a puzzle.
pub const MAX_SIZE: usize = 10;

/// The squares of one line, bit `i` for square `i`.
pub type Bits = u16;

/// A row or a column, counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Row(usize),
    Col(usize),
}

impl Line {
    /// Rows, then columns.
    pub fn all(size: usize) -> impl Iterator<Item = Line> {
        (0..size).map(Line::Row).chain((0..size).map(Line::Col))
    }

    /// The board index of square `i` of the line.
    pub fn at(self, i: usize, size: usize) -> usize {
        match self {
            Line::Row(y) => y * size + i,
            Line::Col(x) => i * size + x,
        }
    }

    /// "Row 3", for the player.
    pub fn name(self) -> String {
        match self {
            Line::Row(y) => format!("Row {}", y + 1),
            Line::Col(x) => format!("Column {}", x + 1),
        }
    }
}

/// The solution of a puzzle: a square picture, row by row, `true` for black.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub size: usize,
    pub black: Vec<bool>,
}

impl Picture {
    /// Rows of `#` and `.`; `None` unless they make a square no larger than [`MAX_SIZE`].
    pub fn parse<'a>(rows: impl IntoIterator<Item = &'a str>) -> Option<Picture> {
        let rows: Vec<&str> = rows.into_iter().collect();
        let size = rows.len();
        if size == 0
            || size > MAX_SIZE
            || rows
                .iter()
                .any(|r| r.len() != size || r.bytes().any(|b| b != b'#' && b != b'.'))
        {
            return None;
        }
        Some(Picture {
            size,
            black: rows
                .iter()
                .flat_map(|r| r.bytes().map(|b| b == b'#'))
                .collect(),
        })
    }

    pub fn clue(&self, line: Line) -> Vec<u8> {
        runs((0..self.size).map(|i| self.black[line.at(i, self.size)]))
    }
}

/// The lengths of the runs of black squares.
fn runs(squares: impl Iterator<Item = bool>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut n = 0;
    for b in squares.chain(std::iter::once(false)) {
        if b {
            n += 1;
        } else if n > 0 {
            out.push(n);
            n = 0;
        }
    }
    out
}

/// What the player has put on a square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    Black,
    /// Known to stay white.
    Cross,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub size: usize,
    pub marks: Vec<Mark>,
}

impl Board {
    pub fn new(size: usize) -> Board {
        Board {
            size,
            marks: vec![Mark::None; size * size],
        }
    }

    /// One character per square, for the saved state.
    pub fn to_text(&self) -> String {
        self.marks
            .iter()
            .map(|m| match m {
                Mark::None => '.',
                Mark::Black => '#',
                Mark::Cross => 'x',
            })
            .collect()
    }

    /// `None` unless `text` is a board of this size.
    pub fn from_text(text: &str, size: usize) -> Option<Board> {
        let marks: Option<Vec<Mark>> = text
            .chars()
            .map(|c| match c {
                '.' => Some(Mark::None),
                '#' => Some(Mark::Black),
                'x' => Some(Mark::Cross),
                _ => None,
            })
            .collect();
        marks
            .filter(|m| m.len() == size * size)
            .map(|marks| Board { size, marks })
    }

    pub fn is_blank(&self) -> bool {
        self.marks.iter().all(|m| *m == Mark::None)
    }

    /// The black squares are those of `p`. (Every puzzle has one solution, so this is the
    /// same as meeting all the clues.)
    pub fn solves(&self, p: &Picture) -> bool {
        self.size == p.size
            && self
                .marks
                .iter()
                .zip(&p.black)
                .all(|(m, b)| (*m == Mark::Black) == *b)
    }

    /// The black squares of the line have the runs its clue asks for.
    pub fn meets(&self, line: Line, clue: &[u8]) -> bool {
        runs((0..self.size).map(|i| self.marks[line.at(i, self.size)] == Mark::Black)) == clue
    }

    /// The squares of the line marked `m`.
    pub fn bits(&self, line: Line, m: Mark) -> Bits {
        (0..self.size)
            .filter(|i| self.marks[line.at(*i, self.size)] == m)
            .fold(0, |b, i| b | 1 << i)
    }

    /// Mark the squares `bits` of the line.
    pub fn put(&mut self, line: Line, bits: Bits, m: Mark) {
        for i in (0..self.size).filter(|i| bits >> i & 1 == 1) {
            self.marks[line.at(i, self.size)] = m;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clues_are_the_runs_of_black() {
        let p = Picture::parse(["##.#", "....", "####", "#.#."]).unwrap();
        assert_eq!(p.clue(Line::Row(0)), [2, 1]);
        assert_eq!(p.clue(Line::Row(1)), [0u8; 0]);
        assert_eq!(p.clue(Line::Row(2)), [4]);
        assert_eq!(p.clue(Line::Col(0)), [1, 2]);
        assert_eq!(p.clue(Line::Col(3)), [1, 1]);
        assert!(Picture::parse(["##", "#"]).is_none() && Picture::parse(["#o", "##"]).is_none());
    }

    #[test]
    fn a_board_is_read_back_and_judged() {
        let p = Picture::parse(["#.", "##"]).unwrap();
        let b = Board::from_text("#x##", 2).unwrap();
        assert_eq!(b.to_text(), "#x##");
        assert!(b.solves(&p) && b.meets(Line::Col(1), &[1]));
        assert!(!Board::new(2).solves(&p));
        assert!(Board::from_text("#x#", 2).is_none() && Board::from_text("#x#?", 2).is_none());
    }
}
