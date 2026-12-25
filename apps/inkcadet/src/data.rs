//! Files: the game's data the user brought, the settings and the high scores.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::dots::Light;
use crate::engine::Score;

/// Which game a data file is of (the engine plays them by slightly different rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// PINBALL.DAT: 3D Pinball for Windows.
    SpaceCadet,
    /// CADET.DAT: the same table in Full Tilt! Pinball.
    FullTilt,
    /// DEMO.DAT: Full Tilt's demo.
    Demo,
}

impl Kind {
    fn of(file: &str) -> Option<Kind> {
        Some(match file.to_ascii_lowercase().as_str() {
            "pinball.dat" => Kind::SpaceCadet,
            "cadet.dat" => Kind::FullTilt,
            "demo.dat" => Kind::Demo,
            _ => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::SpaceCadet => "3D Pinball for Windows",
            Kind::FullTilt => "Full Tilt! Pinball",
            Kind::Demo => "Full Tilt! demo",
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Kind::SpaceCadet => "3dpb",
            Kind::FullTilt => "fulltilt",
            Kind::Demo => "demo",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub path: PathBuf,
    pub kind: Kind,
}

/// Is this a whole data file? The engine believes what the file says of itself, so a file cut
/// short in copying must not reach it.
fn whole(path: &Path) -> bool {
    let mut head = [0u8; 183];
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let len = f.metadata().map_or(0, |m| m.len());
    f.read_exact(&mut head).is_ok()
        && head.starts_with(b"PARTOUT(4.0)RESOURCE\0")
        && i32::from_le_bytes([head[171], head[172], head[173], head[174]]) as u64 == len
}

/// The table in the file at `path`, if it is a whole data file of a name the game used.
pub fn table(path: &Path) -> Option<Table> {
    let kind = Kind::of(path.file_name()?.to_str()?)?;
    whole(path).then(|| Table {
        path: path.to_path_buf(),
        kind,
    })
}

/// The tables under `roots` (up to five folders deep), one of each kind, and the names of
/// files that look like one but are not whole.
pub fn find(roots: &[PathBuf]) -> (Vec<Table>, Vec<String>) {
    fn walk(dir: &Path, deep: u32, found: &mut Vec<Table>, bad: &mut Vec<String>) {
        let Ok(list) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<_> = list.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                if deep > 0 {
                    walk(&path, deep - 1, found, bad);
                }
            } else if let Some(kind) = Kind::of(name) {
                if !whole(&path) {
                    bad.push(name.to_string());
                } else if found.iter().all(|t| t.kind != kind) {
                    found.push(Table { kind, path });
                }
            }
        }
    }
    let (mut found, mut bad) = (Vec::new(), Vec::new());
    for r in roots {
        walk(r, 5, &mut found, &mut bad);
    }
    found.sort_by_key(|t| t.kind);
    (found, bad)
}

/// Write `text` so that a power cut leaves the old file or the new one.
fn write(path: &Path, text: &str) {
    let tmp = path.with_extension("tmp");
    let done = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&tmp, text))
        .and_then(|_| std::fs::File::open(&tmp)?.sync_all())
        .and_then(|_| std::fs::rename(&tmp, path));
    if let Err(e) = done {
        eprintln!("inkcadet: {}: {e}", path.display());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub players: u8,
    pub light: Light,
    /// A picture that stands still is shown once more, which takes shadows away.
    pub clean: bool,
    pub table: Option<Kind>,
    /// The name last entered for a high score.
    pub name: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            players: 1,
            light: Light::Bright,
            clean: true,
            table: None,
            name: String::new(),
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Settings {
        let mut s = Settings::default();
        let text = std::fs::read_to_string(dir.join("settings.txt")).unwrap_or_default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "players" => s.players = v.parse().unwrap_or(1).clamp(1, 4),
                "light" => s.light = Light::from_index(v.parse().unwrap_or(1)),
                "clean" => s.clean = v == "1",
                "table" => {
                    s.table = [Kind::SpaceCadet, Kind::FullTilt, Kind::Demo]
                        .into_iter()
                        .find(|k| k.slug() == v)
                }
                "name" => s.name = v.to_string(),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, dir: &Path) {
        write(
            &dir.join("settings.txt"),
            &format!(
                "players={}\nlight={}\nclean={}\ntable={}\nname={}\n",
                self.players,
                self.light as usize,
                self.clean as u8,
                self.table.map_or("", Kind::slug),
                self.name
            ),
        );
    }
}

fn scores_file(dir: &Path, kind: Kind) -> PathBuf {
    dir.join(format!("scores-{}.txt", kind.slug()))
}

/// The high scores of a table: a line each, the score and the name.
pub fn load_scores(dir: &Path, kind: Kind) -> Vec<Score> {
    let mut list: Vec<Score> = std::fs::read_to_string(scores_file(dir, kind))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (score, name) = l.split_once('\t')?;
            Some(Score {
                score: score.parse().ok().filter(|s| *s >= 0)?,
                name: name.to_string(),
            })
        })
        .collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.score));
    list
}

pub fn save_scores(dir: &Path, kind: Kind, scores: &[Score]) {
    let text: String = scores
        .iter()
        .map(|s| {
            format!(
                "{}\t{}\n",
                s.score,
                s.name.replace(|c: char| c.is_control(), " ")
            )
        })
        .collect();
    write(&scores_file(dir, kind), &text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_scores_come_back() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(d.path()), Settings::default());
        let s = Settings {
            players: 3,
            light: Light::Plain,
            clean: false,
            table: Some(Kind::FullTilt),
            name: "Ada = 1".into(),
        };
        s.save(d.path());
        assert_eq!(Settings::load(d.path()), s);
        let list = vec![
            Score {
                name: "Ada".into(),
                score: 1_250_000,
            },
            Score {
                name: String::new(),
                score: 0,
            },
        ];
        save_scores(d.path(), Kind::SpaceCadet, &list);
        assert_eq!(load_scores(d.path(), Kind::SpaceCadet), list);
        assert!(load_scores(d.path(), Kind::FullTilt).is_empty());
    }

    #[test]
    fn only_whole_files_are_tables() {
        let d = tempfile::tempdir().unwrap();
        let deep = d.path().join("Games/Pinball");
        std::fs::create_dir_all(&deep).unwrap();
        let mut f = b"PARTOUT(4.0)RESOURCE\0".to_vec();
        f.resize(200, 0);
        f[171..175].copy_from_slice(&200i32.to_le_bytes());
        std::fs::write(deep.join("Pinball.dat"), &f).unwrap();
        std::fs::write(d.path().join("CADET.DAT"), &f[..190]).unwrap();
        std::fs::write(d.path().join("other.dat"), &f).unwrap();
        let (found, bad) = find(&[d.path().to_path_buf()]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, Kind::SpaceCadet);
        assert_eq!(bad, ["CADET.DAT"]);
    }
}
