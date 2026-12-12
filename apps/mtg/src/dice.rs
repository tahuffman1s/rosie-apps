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
        let from_os = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_ok();
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0x9E37_79B9, |d| d.as_nanos() as u64);
        Rng::seeded(if from_os { u64::from_le_bytes(b) ^ t.rotate_left(17) } else { t.wrapping_mul(0x9E37_79B9_7F4A_7C15) })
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    D6,
    TwoD6,
    D20,
    Coin,
    /// One of this many players.
    Player(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roll {
    D6(u8),
    TwoD6(u8, u8),
    D20(u8),
    /// True is heads.
    Coin(bool),
    /// Zero-based seat.
    Player(u8),
}

pub fn roll(rng: &mut Rng, kind: Kind) -> Roll {
    let mut d = |n: u32| rng.below(n) as u8 + 1;
    match kind {
        Kind::D6 => Roll::D6(d(6)),
        Kind::TwoD6 => Roll::TwoD6(d(6), d(6)),
        Kind::D20 => Roll::D20(d(20)),
        Kind::Coin => Roll::Coin(d(2) == 1),
        Kind::Player(n) => Roll::Player(d(n.max(1) as u32) - 1),
    }
}

impl Roll {
    /// What was rolled, e.g. "2d6".
    pub fn name(&self) -> &'static str {
        match self {
            Roll::D6(_) => "d6",
            Roll::TwoD6(..) => "2d6",
            Roll::D20(_) => "d20",
            Roll::Coin(_) => "Coin",
            Roll::Player(_) => "First player",
        }
    }

    /// The outcome in words, e.g. "9 (4 + 5)".
    pub fn text(&self) -> String {
        match *self {
            Roll::D6(a) | Roll::D20(a) => a.to_string(),
            Roll::TwoD6(a, b) => format!("{} ({a} + {b})", a + b),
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
        let mut seen6 = [false; 6];
        let mut seen20 = [false; 20];
        let (mut heads, mut tails) = (0, 0);
        for _ in 0..2000 {
            match roll(&mut r, Kind::D6) {
                Roll::D6(v) => seen6[v as usize - 1] = true,
                o => panic!("{o:?}"),
            }
            match roll(&mut r, Kind::D20) {
                Roll::D20(v) => seen20[v as usize - 1] = true,
                o => panic!("{o:?}"),
            }
            match roll(&mut r, Kind::TwoD6) {
                Roll::TwoD6(a, b) => assert!((1..=6).contains(&a) && (1..=6).contains(&b)),
                o => panic!("{o:?}"),
            }
            match roll(&mut r, Kind::Coin) {
                Roll::Coin(true) => heads += 1,
                Roll::Coin(false) => tails += 1,
                o => panic!("{o:?}"),
            }
            match roll(&mut r, Kind::Player(3)) {
                Roll::Player(p) => assert!(p < 3),
                o => panic!("{o:?}"),
            }
        }
        assert!(seen6.iter().all(|s| *s) && seen20.iter().all(|s| *s));
        assert!(heads > 800 && tails > 800, "{heads} {tails}");
    }

    #[test]
    fn text() {
        assert_eq!(Roll::TwoD6(4, 5).text(), "9 (4 + 5)");
        assert_eq!(Roll::Player(2).text(), "Player 3");
        assert_eq!(Roll::Coin(false).text(), "Tails");
    }
}
