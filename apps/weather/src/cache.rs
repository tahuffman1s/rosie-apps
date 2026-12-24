//! The forecast cache: one JSON file per place in a directory (`<data>/cache/`).

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::model::{Forecast, Place, CACHE_VERSION};

/// Largest cache file read back (bytes).
pub const MAX_FILE: u64 = 512 << 10;

/// The cache file name for a place, from its rounded coordinates: "60.3900_5.3242.json".
pub fn file_name(place: &Place) -> String {
    format!("{:.4}_{:.4}.json", place.lat, place.lon)
}

fn path_of(dir: &Path, place: &Place) -> PathBuf {
    dir.join(file_name(place))
}

/// Write `bytes` to `path` atomically: a `.tmp` sibling, synced, then renamed over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Save a forecast under its place (creates `dir`).
pub fn save(dir: &Path, f: &Forecast) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(f).map_err(io::Error::other)?;
    write_atomic(&path_of(dir, &f.place), &bytes)
}

/// The cached forecast of a place; None when absent, oversize, corrupt or of another version.
pub fn load(dir: &Path, place: &Place) -> Option<Forecast> {
    let path = path_of(dir, place);
    if std::fs::metadata(&path).ok()?.len() > MAX_FILE {
        return None;
    }
    let f: Forecast = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (f.version == CACHE_VERSION).then_some(f)
}

/// Delete the cache file of a place (missing is fine).
pub fn remove(dir: &Path, place: &Place) {
    let _ = std::fs::remove_file(path_of(dir, place));
}

/// Delete cache files (and leftover `.tmp` files) of places not in `keep`.
pub fn prune(dir: &Path, keep: &[Place]) {
    let keep: Vec<String> = keep.iter().map(file_name).collect();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ours = name.ends_with(".json") || name.ends_with(".json.tmp");
        if ours && !keep.contains(&name) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Seconds since the forecast was fetched (0 if the clock went backwards).
pub fn age_secs(f: &Forecast, now: i64) -> i64 {
    (now - f.fetched_unix).max(0)
}

/// Whether the forecast is older than `max_age_secs`.
pub fn is_stale(f: &Forecast, now: i64, max_age_secs: i64) -> bool {
    age_secs(f, now) > max_age_secs
}
