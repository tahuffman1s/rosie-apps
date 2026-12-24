//! What is kept between runs: the marks on every puzzle begun, and what was solved.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::grid::{Board, MAX_SIZE};

/// A blot in progress or solved. The blot itself follows from the seed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlotRound {
    pub seed: u64,
    /// The day it belongs to, for a blot of the day.
    pub day: Option<i64>,
    pub marks: String,
    pub solved: bool,
}

impl BlotRound {
    pub fn new(seed: u64, day: Option<i64>) -> BlotRound {
        BlotRound {
            seed,
            day,
            marks: Board::new(MAX_SIZE).to_text(),
            solved: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureRound {
    pub marks: String,
    /// Stays set when the picture is begun again.
    #[serde(default)]
    pub solved: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    /// By the picture's name.
    pub pictures: BTreeMap<String, PictureRound>,
    pub daily: Option<BlotRound>,
    pub blot: Option<BlotRound>,
    /// Blots solved, those of the day and the others.
    pub dailies_solved: u32,
    pub blots_solved: u32,
}

impl Save {
    /// A missing or broken file is a fresh start; marks that fit no board are dropped.
    pub fn load(path: &Path) -> Save {
        let mut s: Save = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let fits = |r: &BlotRound| Board::from_text(&r.marks, MAX_SIZE).is_some();
        s.daily = s.daily.filter(|r| fits(r) && r.day.is_some());
        s.blot = s.blot.filter(|r| fits(r) && r.day.is_none());
        s
    }

    /// Through a temporary file, so a power cut leaves the old one whole. Errors are ignored:
    /// the game works without its file.
    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    pub fn pictures_solved(&self) -> usize {
        crate::puzzles::all()
            .iter()
            .filter(|(n, _)| self.pictures.get(*n).is_some_and(|r| r.solved))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_and_read_back_and_a_broken_file_is_a_fresh_start() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/state.json");
        let mut s = Save {
            blots_solved: 3,
            daily: Some(BlotRound::new(7, Some(20_799))),
            blot: Some(BlotRound::new(u64::MAX, None)),
            ..Save::default()
        };
        s.pictures.insert(
            "A cat".into(),
            PictureRound {
                marks: "#x.".into(),
                solved: true,
            },
        );
        s.save(&p);
        assert_eq!(Save::load(&p), s);
        assert_eq!(s.pictures_solved(), 1);

        std::fs::write(&p, b"{not json").unwrap();
        assert_eq!(Save::load(&p), Save::default());
        std::fs::write(
            &p,
            br##"{"blot":{"seed":4,"marks":"#"},"daily":{"seed":4}}"##,
        )
        .unwrap();
        assert_eq!(Save::load(&p), Save::default());
    }
}
