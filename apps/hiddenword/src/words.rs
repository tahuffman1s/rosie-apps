//! The word lists (built by `lists/build.py` from SCOWL) and how a word is picked.
//!
//! A list is one word per line, sorted, all of one length: fixed-width records, so a word
//! is found by binary search and the n-th word by its offset, without building a table.

use std::io::Read;

/// Word lengths the game is played with.
pub const LENGTHS: [usize; 4] = [4, 5, 6, 7];
/// Length of the word of the day.
pub const DAILY_LEN: usize = 5;

const ANSWERS: [&str; 4] = [
    include_str!("../lists/answers-4.txt"),
    include_str!("../lists/answers-5.txt"),
    include_str!("../lists/answers-6.txt"),
    include_str!("../lists/answers-7.txt"),
];
const ACCEPTED: [&str; 4] = [
    include_str!("../lists/words-4.txt"),
    include_str!("../lists/words-5.txt"),
    include_str!("../lists/words-6.txt"),
    include_str!("../lists/words-7.txt"),
];

fn list(lists: &'static [&'static str; 4], len: usize) -> &'static str {
    LENGTHS
        .iter()
        .position(|l| *l == len)
        .map_or("", |i| lists[i])
}

fn nth(list: &'static str, len: usize, i: usize) -> &'static str {
    let at = i * (len + 1);
    list.get(at..at + len).unwrap_or("")
}

fn contains(list: &'static str, word: &str) -> bool {
    let len = word.len();
    let (mut lo, mut hi) = (0, list.len() / (len + 1));
    while lo < hi {
        let mid = (lo + hi) / 2;
        match nth(list, len, mid).cmp(word) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
        }
    }
    false
}

/// How many words of this length can be the hidden word.
pub fn answer_count(len: usize) -> usize {
    list(&ANSWERS, len).len() / (len + 1)
}

/// The `i`-th hidden word of this length (in alphabetical order).
pub fn answer(len: usize, i: usize) -> &'static str {
    nth(list(&ANSWERS, len), len, i)
}

/// Whether `word` (lowercase) may be the hidden word.
pub fn is_answer(word: &str) -> bool {
    contains(list(&ANSWERS, word.len()), word)
}

/// Whether `word` (lowercase) is taken as a guess.
pub fn accepted(word: &str) -> bool {
    contains(list(&ACCEPTED, word.len()), word)
}

/// xorshift64* (the clock if `/dev/urandom` fails).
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
    pub fn below(&mut self, n: usize) -> usize {
        let n = n.max(1) as u64;
        let zone = u64::MAX - u64::MAX % n;
        loop {
            let v = self.next();
            if v < zone {
                return (v % n) as usize;
            }
        }
    }
}

/// A hidden word of this length, picked at random; `avoid` (the word just played) is not
/// picked again.
pub fn random(len: usize, rng: &mut Rng, avoid: &str) -> &'static str {
    let n = answer_count(len);
    for _ in 0..8 {
        let w = answer(len, rng.below(n));
        if w != avoid {
            return w;
        }
    }
    answer(len, rng.below(n))
}

/// The word of day `day` (days since 1970-01-01, local time). The same on every device with
/// the same word list. The list is gone through in a shuffled order, so no word comes back
/// before all the others have had their day; each pass is shuffled differently.
pub fn daily(day: i64) -> &'static str {
    let n = answer_count(DAILY_LEN) as i64;
    let (pass, at) = (day.div_euclid(n), day.rem_euclid(n) as usize);
    let mut rng =
        Rng::seeded(0x48_6964_6465_6e57 ^ (pass as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut order: Vec<u32> = (0..n as u32).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, rng.below(i + 1));
    }
    answer(DAILY_LEN, order[at] as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_sorted_fixed_width_and_answers_are_accepted() {
        for len in LENGTHS {
            for lists in [&ANSWERS, &ACCEPTED] {
                let l = list(lists, len);
                assert_eq!(l.len() % (len + 1), 0, "{len}");
                let words: Vec<&str> = l.lines().collect();
                assert!(words.len() > 1000, "{len}: {}", words.len());
                assert!(
                    words
                        .iter()
                        .all(|w| w.len() == len && w.bytes().all(|b| b.is_ascii_lowercase())),
                    "{len}"
                );
                assert!(
                    words.windows(2).all(|w| w[0] < w[1]),
                    "{len}: sorted, no doubles"
                );
            }
            for i in 0..answer_count(len) {
                let w = answer(len, i);
                assert!(accepted(w) && is_answer(w), "{w}");
            }
        }
    }

    #[test]
    fn lookups() {
        for w in ["word", "house", "colour", "color", "zymurgy", "quiz"] {
            assert!(accepted(w), "{w}");
        }
        for w in ["", "a", "xqzv", "houze", "abcdefgh", "House"] {
            assert!(!accepted(w), "{w}");
        }
        assert!(is_answer("house") && is_answer("apple"));
        // Neither spelling of a word the dialects disagree on, no plain plurals.
        assert!(
            !is_answer("color")
                && !is_answer("colour")
                && !is_answer("houses")
                && !is_answer("walked")
        );
    }

    #[test]
    fn the_word_of_the_day_is_fixed_and_does_not_repeat_within_a_pass() {
        let n = answer_count(DAILY_LEN) as i64;
        assert_eq!(daily(20_800), daily(20_800));
        let mut seen = std::collections::HashSet::new();
        for d in 0..n {
            assert!(seen.insert(daily(d)), "day {d}");
        }
        assert!(
            (0..50).any(|d| daily(d) != daily(d + n)),
            "the next pass has another order"
        );
        assert_eq!(daily(-1).len(), DAILY_LEN);
    }

    #[test]
    fn random_words_have_the_length_and_avoid_the_last_one() {
        let mut r = Rng::seeded(7);
        for len in LENGTHS {
            let mut last = "";
            for _ in 0..200 {
                let w = random(len, &mut r, last);
                assert!(w.len() == len && w != last);
                last = w;
            }
        }
    }
}
