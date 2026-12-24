//! The app's settings and saved places, kept as `settings.json` in the data directory.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cache::write_atomic;
use crate::model::Place;
use crate::units::{ClockPref, PrecipUnit, TempUnit, WindUnit};

/// Most places that can be saved.
pub const MAX_PLACES: usize = 12;
/// Places closer than this (degrees, both axes) count as the same place.
const SAME_PLACE_DEG: f64 = 0.01;

/// How often the forecast refreshes by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefreshEvery {
    Off,
    Min30,
    #[default]
    H1,
    H3,
}

impl RefreshEvery {
    /// The interval in seconds; 0 for Off.
    pub fn secs(self) -> i64 {
        match self {
            RefreshEvery::Off => 0,
            RefreshEvery::Min30 => 1800,
            RefreshEvery::H1 => 3600,
            RefreshEvery::H3 => 3 * 3600,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            RefreshEvery::Off => "Off",
            RefreshEvery::Min30 => "Every 30 minutes",
            RefreshEvery::H1 => "Every hour",
            RefreshEvery::H3 => "Every 3 hours",
        }
    }
    /// The next value when cycling in settings.
    pub fn next(self) -> RefreshEvery {
        match self {
            RefreshEvery::Off => RefreshEvery::Min30,
            RefreshEvery::Min30 => RefreshEvery::H1,
            RefreshEvery::H1 => RefreshEvery::H3,
            RefreshEvery::H3 => RefreshEvery::Off,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub temp: TempUnit,
    pub wind: WindUnit,
    pub precip: PrecipUnit,
    pub clock: ClockPref,
    pub refresh: RefreshEvery,
    pub places: Vec<Place>,
    /// Index into `places` of the one shown.
    pub current: usize,
}

impl Settings {
    /// Load `settings.json` from `dir`; defaults when missing or corrupt. Out-of-range data
    /// (too many places, a bad `current`) is repaired.
    pub fn load(dir: &Path) -> Settings {
        let mut s: Settings = std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        s.places.truncate(MAX_PLACES);
        s.current = s.current.min(s.places.len().saturating_sub(1));
        s
    }

    /// Save to `settings.json` in `dir` (atomic; creates `dir`).
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(&dir.join("settings.json"), &bytes)
    }

    /// Add a place. Returns its index: the existing one if a place within 0.01 degrees is
    /// already saved, None if the list is full. Does not change `current`.
    pub fn add_place(&mut self, p: Place) -> Option<usize> {
        if let Some(i) = self.places.iter().position(|q| {
            (q.lat - p.lat).abs() < SAME_PLACE_DEG && (q.lon - p.lon).abs() < SAME_PLACE_DEG
        }) {
            return Some(i);
        }
        if self.places.len() >= MAX_PLACES {
            return None;
        }
        self.places.push(p);
        Some(self.places.len() - 1)
    }

    /// Remove the place at `i`, keeping `current` on the same place (or the nearest one).
    /// False if `i` is out of range.
    pub fn remove_place(&mut self, i: usize) -> bool {
        if i >= self.places.len() {
            return false;
        }
        self.places.remove(i);
        if i < self.current {
            self.current -= 1;
        }
        self.current = self.current.min(self.places.len().saturating_sub(1));
        true
    }

    /// Move the place at `from` to position `to`, keeping `current` on the same place.
    /// False if either index is out of range.
    pub fn move_place(&mut self, from: usize, to: usize) -> bool {
        let n = self.places.len();
        if from >= n || to >= n {
            return false;
        }
        let p = self.places.remove(from);
        self.places.insert(to, p);
        if self.current == from {
            self.current = to;
        } else if from < self.current && self.current <= to {
            self.current -= 1;
        } else if to <= self.current && self.current < from {
            self.current += 1;
        }
        true
    }

    /// The place being shown.
    pub fn current_place(&self) -> Option<&Place> {
        self.places.get(self.current)
    }
}
