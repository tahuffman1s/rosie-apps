//! Small persisted settings: `$ROSIE_APP_DATA/settings`, `key=value` lines.

use std::path::{Path, PathBuf};

pub const BACK_MAX: u32 = 6;
pub const FWD_MIN: u32 = 1;
pub const FWD_MAX: u32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Months of history to sync (0..=6).
    pub months_back: u32,
    /// Months of future to sync (1..=24).
    pub months_forward: u32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            months_back: 1,
            months_forward: 12,
        }
    }
}

pub fn path(data: &Path) -> PathBuf {
    data.join("settings")
}

impl Settings {
    pub fn load(data: &Path) -> Settings {
        let mut s = Settings::default();
        let text = std::fs::read_to_string(path(data)).unwrap_or_default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let Ok(n) = v.trim().parse::<u32>() else {
                continue;
            };
            match k.trim() {
                "months_back" => s.months_back = n.min(BACK_MAX),
                "months_forward" => s.months_forward = n.clamp(FWD_MIN, FWD_MAX),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, data: &Path) {
        let _ = std::fs::create_dir_all(data);
        let text = format!(
            "months_back={}\nmonths_forward={}\n",
            self.months_back, self.months_forward
        );
        let _ = crate::store::write_atomic(&path(data), text.as_bytes());
    }

    pub fn step_back(&mut self, d: i32) {
        self.months_back = (self.months_back as i32 + d).clamp(0, BACK_MAX as i32) as u32;
    }

    pub fn step_forward(&mut self, d: i32) {
        self.months_forward =
            (self.months_forward as i32 + d).clamp(FWD_MIN as i32, FWD_MAX as i32) as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_clamp() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(d.path()), Settings::default());
        let mut s = Settings::default();
        s.step_back(-5);
        s.step_forward(100);
        assert_eq!((s.months_back, s.months_forward), (0, 24));
        s.save(d.path());
        assert_eq!(Settings::load(d.path()), s);
        std::fs::write(path(d.path()), "months_back=99\nmonths_forward=0\nx\n").unwrap();
        assert_eq!(
            Settings::load(d.path()),
            Settings {
                months_back: 6,
                months_forward: 1
            }
        );
    }
}
