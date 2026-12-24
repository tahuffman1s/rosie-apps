//! Dice, coin and "who goes first", on a small generator seeded from the system.

use std::io::Read;

/// xorshift64* seeded from `/dev/urandom` (the clock if that fails).
pub struct Rng(u64);

impl Rng {
    pub fn seeded(seed: u64) -> Rng {
        Rng(seed.max(1))
    }

    pub fn system() -> Rng {
        let mut b = [0u8; 8];
        let from_os = std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut b))
            .is_ok();
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9, |d| d.as_nanos() as u64);
        Rng::seeded(if from_os {
            u64::from_le_bytes(b) ^ t.rotate_left(17)
        } else {
            t.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        })
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..n` (no modulo bias).
    pub fn below(&mut self, n: u32) -> u32 {
        let n = n.max(1) as u64;
        let zone = u64::MAX - u64::MAX % n;
        loop {
            let v = self.next();
            if v < zone {
                return (v % n) as u32;
            }
        }
    }
}

/// Sides a die can have.
pub const SIDES: [u8; 6] = [4, 6, 8, 10, 12, 20];
/// Most dice in one roll.
pub const MAX_DICE: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// This many dice with this many sides.
    Dice {
        sides: u8,
        count: u8,
    },
    Coin,
    /// One of this many players.
    Player(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Roll {
    Dice {
        sides: u8,
        values: Vec<u8>,
    },
    /// True is heads.
    Coin(bool),
    /// Zero-based seat.
    Player(u8),
}

pub fn roll(rng: &mut Rng, kind: Kind) -> Roll {
    match kind {
        Kind::Dice { sides, count } => {
            let sides = sides.max(2);
            Roll::Dice {
                sides,
                values: (0..count.clamp(1, MAX_DICE))
                    .map(|_| rng.below(sides as u32) as u8 + 1)
                    .collect(),
            }
        }
        Kind::Coin => Roll::Coin(rng.below(2) == 0),
        Kind::Player(n) => Roll::Player(rng.below(n.max(1) as u32) as u8),
    }
}

impl Roll {
    /// What was rolled, e.g. "2d6".
    pub fn name(&self) -> String {
        match self {
            Roll::Dice { sides, values } if values.len() == 1 => format!("d{sides}"),
            Roll::Dice { sides, values } => format!("{}d{sides}", values.len()),
            Roll::Coin(_) => "Coin".into(),
            Roll::Player(_) => "First player".into(),
        }
    }

    pub fn total(&self) -> u32 {
        match self {
            Roll::Dice { values, .. } => values.iter().map(|v| *v as u32).sum(),
            _ => 0,
        }
    }

    /// The outcome in words, e.g. "9 (4 + 5)".
    pub fn text(&self) -> String {
        match self {
            Roll::Dice { values, .. } if values.len() == 1 => values[0].to_string(),
            Roll::Dice { values, .. } => format!(
                "{} ({})",
                self.total(),
                values
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" + ")
            ),
            Roll::Coin(true) => "Heads".into(),
            Roll::Coin(false) => "Tails".into(),
            Roll::Player(p) => format!("Player {}", p + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_stay_in_range_and_reach_every_face() {
        let mut r = Rng::seeded(42);
        for sides in SIDES {
            let mut seen = vec![false; sides as usize];
            for _ in 0..400 {
                match roll(&mut r, Kind::Dice { sides, count: 3 }) {
                    Roll::Dice { sides: s, values } => {
                        assert_eq!((s, values.len()), (sides, 3));
                        values.iter().for_each(|v| seen[*v as usize - 1] = true);
                    }
                    o => panic!("{o:?}"),
                }
            }
            assert!(seen.iter().all(|s| *s), "d{sides}");
        }
        let (mut heads, mut tails) = (0, 0);
        for _ in 0..2000 {
            match roll(&mut r, Kind::Coin) {
                Roll::Coin(true) => heads += 1,
                Roll::Coin(false) => tails += 1,
                o => panic!("{o:?}"),
            }
            assert!(matches!(roll(&mut r, Kind::Player(3)), Roll::Player(p) if p < 3));
        }
        assert!(heads > 800 && tails > 800, "{heads} {tails}");
        assert!(
            matches!(roll(&mut r, Kind::Dice { sides: 6, count: 99 }), Roll::Dice { values, .. } if values.len() == MAX_DICE as usize)
        );
    }

    #[test]
    fn text() {
        let two = Roll::Dice {
            sides: 6,
            values: vec![4, 5],
        };
        assert_eq!(
            (two.name().as_str(), two.text().as_str()),
            ("2d6", "9 (4 + 5)")
        );
        let one = Roll::Dice {
            sides: 20,
            values: vec![17],
        };
        assert_eq!((one.name().as_str(), one.text().as_str()), ("d20", "17"));
        assert_eq!(Roll::Player(2).text(), "Player 3");
        assert_eq!(Roll::Coin(false).text(), "Tails");
    }
}
