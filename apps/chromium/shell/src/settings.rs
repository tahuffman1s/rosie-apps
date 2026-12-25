//! The app's own settings, `settings.txt` in its data folder: `name=value` lines.

use std::fs;
use std::path::{Path, PathBuf};

/// How large pages are drawn, per cent. The panel has 150 dots an inch where pages count
/// on 96: at 150 % a page is 550 of its pixels wide and most sites show their phone layout.
pub const SCALES: [u32; 4] = [125, 150, 175, 200];

pub struct Settings {
    file: PathBuf,
    pub scale: u32,
    /// Do not load from the hosts in `../blocked-hosts.txt`.
    pub block: bool,
}

impl Settings {
    pub fn load(data: &Path) -> Settings {
        let mut s = Settings {
            file: data.join("settings.txt"),
            scale: 150,
            block: true,
        };
        for line in fs::read_to_string(&s.file).unwrap_or_default().lines() {
            match line.split_once('=') {
                Some(("scale", v)) => {
                    s.scale = v
                        .parse()
                        .ok()
                        .filter(|v| SCALES.contains(v))
                        .unwrap_or(s.scale)
                }
                Some(("block", v)) => s.block = v != "0",
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let text = format!("scale={}\nblock={}\n", self.scale, u8::from(self.block));
        if let Err(e) = fs::write(&self.file, text) {
            eprintln!("chromium: {}: {e}", self.file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_and_read() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Settings::load(d.path());
        assert_eq!((s.scale, s.block), (150, true));
        (s.scale, s.block) = (200, false);
        s.save();
        let s = Settings::load(d.path());
        assert_eq!((s.scale, s.block), (200, false));
        fs::write(d.path().join("settings.txt"), "scale=7\nnonsense\n").unwrap();
        assert_eq!(Settings::load(d.path()).scale, 150);
    }
}
