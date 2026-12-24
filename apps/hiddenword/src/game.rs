//! One round: the hidden word, the guesses made, and how a guess is marked.

use serde::{Deserialize, Serialize};

use crate::words;

/// Guesses in a round.
pub const MAX_GUESSES: usize = 6;

/// What a letter of a guess turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// Not in the word (or not this many times).
    Miss,
    /// In the word, somewhere else.
    Near,
    /// In the word, right here.
    Hit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Won,
    Lost,
}

/// Why a guess was not taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reject {
    /// The round is over.
    Over,
    Short,
    /// Not a word the game knows.
    Unknown,
    /// Hard mode: the letter at this place (zero-based) is known.
    MustPlace(usize, char),
    /// Hard mode: this letter is known to be in the word.
    MustUse(char),
}

impl Reject {
    pub fn text(&self) -> String {
        match self {
            Reject::Over => "This round is over.".into(),
            Reject::Short => "Not enough letters.".into(),
            Reject::Unknown => "Not in the word list.".into(),
            Reject::MustPlace(i, c) => format!(
                "Hard mode: letter {} must be {}.",
                i + 1,
                c.to_ascii_uppercase()
            ),
            Reject::MustUse(c) => {
                format!("Hard mode: the guess must use {}.", c.to_ascii_uppercase())
            }
        }
    }
}

/// Marks for `guess` against `answer` (same length, lowercase). A letter is marked at most
/// as often as the word has it: exact places first, then from the left.
pub fn score(answer: &str, guess: &str) -> Vec<Mark> {
    let (a, g) = (answer.as_bytes(), guess.as_bytes());
    let mut marks = vec![Mark::Miss; g.len()];
    let mut left = [0u8; 256];
    for (i, c) in a.iter().enumerate() {
        if g.get(i) == Some(c) {
            marks[i] = Mark::Hit;
        } else {
            left[*c as usize] += 1;
        }
    }
    for (i, c) in g.iter().enumerate() {
        if marks[i] != Mark::Hit && left[*c as usize] > 0 {
            left[*c as usize] -= 1;
            marks[i] = Mark::Near;
        }
    }
    marks
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub answer: String,
    #[serde(default)]
    pub guesses: Vec<String>,
    /// The day this is the word of (days since 1970-01-01, local); `None` for practice.
    #[serde(default)]
    pub day: Option<i64>,
}

impl Game {
    pub fn new(answer: &str, day: Option<i64>) -> Game {
        Game {
            answer: answer.to_string(),
            guesses: Vec::new(),
            day,
        }
    }

    /// Whether this can be played: a saved file may hold anything.
    pub fn sound(&self) -> bool {
        words::is_answer(&self.answer)
            && self.guesses.len() <= MAX_GUESSES
            && self
                .guesses
                .iter()
                .all(|g| g.len() == self.answer.len() && g.bytes().all(|b| b.is_ascii_lowercase()))
    }

    pub fn len(&self) -> usize {
        self.answer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.answer.is_empty()
    }

    pub fn state(&self) -> State {
        if self.guesses.last().is_some_and(|g| *g == self.answer) {
            State::Won
        } else if self.guesses.len() >= MAX_GUESSES {
            State::Lost
        } else {
            State::Playing
        }
    }

    pub fn marks(&self, row: usize) -> Vec<Mark> {
        self.guesses
            .get(row)
            .map_or(Vec::new(), |g| score(&self.answer, g))
    }

    /// The best mark each letter a..z has had so far (`None`: not tried).
    pub fn letters(&self) -> [Option<Mark>; 26] {
        let mut out = [None; 26];
        for g in &self.guesses {
            for (c, m) in g.bytes().zip(score(&self.answer, g)) {
                let slot = &mut out[(c - b'a') as usize];
                *slot = (*slot).max(Some(m));
            }
        }
        out
    }

    /// What hard mode asks of the next guess: every found place kept, every found letter used
    /// as often as it is known to be there.
    fn hard_check(&self, guess: &str) -> Result<(), Reject> {
        let g = guess.as_bytes();
        for prev in &self.guesses {
            let marks = score(&self.answer, prev);
            let mut need = [0u8; 26];
            for (i, (c, m)) in prev.bytes().zip(marks).enumerate() {
                if m == Mark::Hit && g[i] != c {
                    return Err(Reject::MustPlace(i, c as char));
                }
                if m != Mark::Miss {
                    need[(c - b'a') as usize] += 1;
                }
            }
            for (l, n) in need.iter().enumerate() {
                let c = b'a' + l as u8;
                if g.iter().filter(|x| **x == c).count() < *n as usize {
                    return Err(Reject::MustUse(c as char));
                }
            }
        }
        Ok(())
    }

    /// Make a guess (lowercase). `hard`: found letters must be used again.
    pub fn guess(&mut self, word: &str, hard: bool) -> Result<State, Reject> {
        if self.state() != State::Playing {
            return Err(Reject::Over);
        }
        if word.len() < self.len() {
            return Err(Reject::Short);
        }
        if !words::accepted(word) || word.len() != self.len() {
            return Err(Reject::Unknown);
        }
        if hard {
            self.hard_check(word)?;
        }
        self.guesses.push(word.to_string());
        Ok(self.state())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Mark::*;

    #[test]
    fn marks() {
        assert_eq!(score("crane", "crane"), [Hit; 5]);
        assert_eq!(score("crane", "nacre"), [Near, Near, Near, Near, Hit]);
        assert_eq!(score("crane", "pilot"), [Miss; 5]);
        // One E in the word: only one of the guess's two is marked, the exact one first.
        assert_eq!(score("crane", "eerie"), [Miss, Miss, Near, Miss, Hit]);
        assert_eq!(score("abbey", "babes"), [Near, Near, Hit, Hit, Miss]);
        assert_eq!(score("llama", "allay"), [Near, Hit, Near, Near, Miss]);
    }

    #[test]
    fn a_round_is_won_or_lost() {
        let mut g = Game::new("crane", None);
        assert_eq!(g.guess("cran", false), Err(Reject::Short));
        assert_eq!(g.guess("crnae", false), Err(Reject::Unknown));
        assert_eq!(g.guess("cranes", false), Err(Reject::Unknown));
        assert_eq!(g.guess("pilot", false), Ok(State::Playing));
        assert_eq!(g.guess("crane", false), Ok(State::Won));
        assert_eq!(g.guess("crane", false), Err(Reject::Over));
        assert_eq!(g.guesses.len(), 2);

        let mut g = Game::new("crane", None);
        for i in 0..MAX_GUESSES {
            assert_eq!(
                g.guess("pilot", false),
                Ok(if i + 1 < MAX_GUESSES {
                    State::Playing
                } else {
                    State::Lost
                })
            );
        }
        assert_eq!(g.state(), State::Lost);
    }

    #[test]
    fn letters_keep_their_best_mark() {
        let mut g = Game::new("crane", None);
        g.guess("nacre", false).unwrap();
        g.guess("crown", false).unwrap();
        let l = g.letters();
        let at = |c: char| l[(c as u8 - b'a') as usize];
        assert_eq!(
            (at('c'), at('n'), at('e'), at('o'), at('z')),
            (Some(Hit), Some(Near), Some(Hit), Some(Miss), None)
        );
    }

    #[test]
    fn hard_mode_holds_you_to_what_you_found() {
        let mut g = Game::new("crane", None);
        g.guess("cable", true).unwrap(); // C and E in place, A elsewhere
        assert_eq!(g.guess("pilot", true), Err(Reject::MustPlace(0, 'c')));
        assert_eq!(g.guess("chose", true), Err(Reject::MustUse('a')));
        assert_eq!(g.guess("chafe", true), Ok(State::Playing));
        assert_eq!(
            g.guess("pilot", false),
            Ok(State::Playing),
            "without hard mode anything goes"
        );
        assert_eq!(
            Reject::MustPlace(0, 'c').text(),
            "Hard mode: letter 1 must be C."
        );
    }

    #[test]
    fn a_saved_round_is_checked() {
        assert!(Game::new("crane", Some(3)).sound());
        assert!(!Game::new("zzzzz", None).sound());
        let mut g = Game::new("crane", None);
        g.guesses = vec!["toolong".into()];
        assert!(!g.sound());
        let back: Game = serde_json::from_str(r#"{"answer":"crane"}"#).unwrap();
        assert_eq!(back, Game::new("crane", None));
    }
}
