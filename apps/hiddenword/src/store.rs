//! What is kept between runs: the rounds in progress, the settings and the statistics.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::game::{Game, State, MAX_GUESSES};
use crate::words::{DAILY_LEN, LENGTHS};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub played: u32,
    pub won: u32,
    /// Rounds won in a row (words of the day: days in a row).
    pub streak: u32,
    pub best: u32,
    /// Rounds won with 1, 2, ... guesses.
    pub dist: [u32; MAX_GUESSES],
    /// The day of the last word of the day that was won.
    pub last_day: Option<i64>,
}

impl Stats {
    /// Count a finished round.
    pub fn record(&mut self, game: &Game) {
        let won = match game.state() {
            State::Playing => return,
            State::Won => true,
            State::Lost => false,
        };
        self.played += 1;
        if !won {
            self.streak = 0;
            return;
        }
        self.won += 1;
        self.dist[(game.guesses.len() - 1).min(MAX_GUESSES - 1)] += 1;
        // A day missed ends a streak of words of the day.
        let follows = match (game.day, self.last_day) {
            (Some(d), Some(last)) => d == last + 1,
            (Some(_), None) => false,
            (None, _) => true,
        };
        self.streak = if follows { self.streak + 1 } else { 1 };
        self.best = self.best.max(self.streak);
        if game.day.is_some() {
            self.last_day = game.day;
        }
    }

    /// The streak as it stands on `today`: a day without the word ends it.
    pub fn streak_on(&self, today: Option<i64>) -> u32 {
        match (today, self.last_day) {
            (Some(t), Some(last)) if t > last + 1 => 0,
            _ => self.streak,
        }
    }

    pub fn percent(&self) -> u32 {
        if self.played == 0 {
            0
        } else {
            (self.won * 100 + self.played / 2) / self.played
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    pub hard: bool,
    /// Word length of practice rounds.
    pub length: usize,
    pub daily: Option<Game>,
    pub practice: Option<Game>,
    pub daily_stats: Stats,
    pub practice_stats: Stats,
}

impl Default for Save {
    fn default() -> Save {
        Save {
            hard: false,
            length: DAILY_LEN,
            daily: None,
            practice: None,
            daily_stats: Stats::default(),
            practice_stats: Stats::default(),
        }
    }
}

impl Save {
    /// A missing or broken file is a fresh start; rounds that cannot be played are dropped.
    pub fn load(path: &Path) -> Save {
        let mut s: Save = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if !LENGTHS.contains(&s.length) {
            s.length = DAILY_LEN;
        }
        s.daily = s
            .daily
            .filter(|g| g.sound() && g.day.is_some() && g.len() == DAILY_LEN);
        s.practice = s.practice.filter(|g| g.sound() && g.day.is_none());
        s
    }

    pub fn save(&self, path: &Path) {
        write_atomic(path, &serde_json::to_vec(self).unwrap_or_default());
    }
}

/// Write through a temporary file so a power cut leaves the old file whole. Errors are
/// ignored: the game works without its file.
pub fn write_atomic(path: &Path, bytes: &[u8]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn played(answer: &str, guesses: &[&str], day: Option<i64>) -> Game {
        let mut g = Game::new(answer, day);
        for w in guesses {
            g.guess(w, false).unwrap();
        }
        g
    }

    #[test]
    fn statistics_count_rounds_and_streaks() {
        let mut s = Stats::default();
        s.record(&played("crane", &["pilot"], None));
        assert_eq!(s.played, 0, "a round in progress is not counted");
        s.record(&played("crane", &["pilot", "crane"], None));
        s.record(&played("crane", &["crane"], None));
        assert_eq!(
            (s.played, s.won, s.streak, s.best, s.dist),
            (2, 2, 2, 2, [1, 1, 0, 0, 0, 0])
        );
        s.record(&played("crane", &["pilot"; 6], None));
        assert_eq!(
            (s.played, s.won, s.streak, s.best, s.percent()),
            (3, 2, 0, 2, 67)
        );
        assert_eq!(Stats::default().percent(), 0);
    }

    #[test]
    fn a_missed_day_ends_the_daily_streak() {
        let mut s = Stats::default();
        for d in [10, 11, 12] {
            s.record(&played("crane", &["crane"], Some(d)));
        }
        assert_eq!((s.streak, s.best, s.last_day), (3, 3, Some(12)));
        assert_eq!(
            (
                s.streak_on(Some(12)),
                s.streak_on(Some(13)),
                s.streak_on(Some(14)),
                s.streak_on(None)
            ),
            (3, 3, 0, 3)
        );
        s.record(&played("crane", &["crane"], Some(14)));
        assert_eq!((s.streak, s.best), (1, 3));
    }

    #[test]
    fn saved_and_read_back_and_a_broken_file_is_a_fresh_start() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/state.json");
        let mut s = Save {
            hard: true,
            length: 6,
            ..Save::default()
        };
        s.practice = Some(played("crane", &["pilot"], None));
        s.daily = Some(played("apple", &["apple"], Some(20_800)));
        s.daily_stats.record(s.daily.as_ref().unwrap());
        s.save(&p);
        assert_eq!(Save::load(&p), s);

        std::fs::write(&p, b"{not json").unwrap();
        assert_eq!(Save::load(&p), Save::default());
        std::fs::write(
            &p,
            br#"{"length":12,"practice":{"answer":"qqqqq"},"daily":{"answer":"crane"}}"#,
        )
        .unwrap();
        let s = Save::load(&p);
        assert_eq!((s.length, s.practice, s.daily), (DAILY_LEN, None, None));
        assert_eq!(Save::load(&d.path().join("none.json")), Save::default());
    }
}
