//! What is kept between runs: the place.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::places::{self, Place};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    /// The name of the place chosen, one of [`places::PLACES`].
    pub place: Option<String>,
}

impl Save {
    /// A missing or broken file is a fresh start.
    pub fn load(path: &Path) -> Save {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Through a temporary file, so that a power cut leaves the old file whole. Errors are
    /// ignored: the app works without its file.
    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, serde_json::to_vec(self).unwrap_or_default()).is_ok()
            && std::fs::rename(&tmp, path).is_err()
        {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    pub fn place(&self) -> Option<&'static Place> {
        self.place.as_deref().and_then(places::find)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_and_read_back() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/state.json");
        assert_eq!(Save::load(&p), Save::default());
        let s = Save {
            place: Some("Oslo".into()),
        };
        s.save(&p);
        assert_eq!(Save::load(&p), s);
        assert_eq!(s.place().map(|p| p.name), Some("Oslo"));
        std::fs::write(&p, b"{broken").unwrap();
        assert_eq!(Save::load(&p), Save::default());
        assert_eq!(
            Save {
                place: Some("Atlantis".into())
            }
            .place(),
            None
        );
    }
}
