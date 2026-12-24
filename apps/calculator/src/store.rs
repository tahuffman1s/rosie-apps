//! What is kept between runs: the expression, the last answer, the history and the settings,
//! in `state.json` in the app's data folder.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::calc::Calc;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    pub calc: Calc,
    /// The scientific keys are shown.
    pub scientific: bool,
}

impl Save {
    /// The saved state; a missing or broken file is a fresh start.
    pub fn load(path: &Path) -> Save {
        let mut s: Save = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        s.calc.history.truncate(crate::calc::HISTORY);
        if !s.calc.ans.is_finite() {
            s.calc.ans = 0.0;
        }
        s
    }

    /// Written to a file beside it first, then moved over it, so that a run cut short leaves
    /// the old state whole.
    pub fn save(&self, path: &Path) {
        let Ok(json) = serde_json::to_vec_pretty(self) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::{Entry, Key};
    use crate::eval::Angle;

    #[test]
    fn saved_and_read_back_and_a_broken_file_is_a_fresh_start() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/state.json");
        let mut s = Save {
            scientific: true,
            ..Save::default()
        };
        s.calc.angle = Angle::Rad;
        for k in [
            Key::Digit('4'),
            Key::Func("sin("),
            Key::Const("π"),
            Key::Equals,
            Key::Digit('2'),
        ] {
            s.calc.press(k);
        }
        s.save(&p);
        let back = Save::load(&p);
        assert_eq!(back, s);
        assert_eq!(
            back.calc.history,
            [Entry {
                expr: "4sin(π".into(),
                value: 0.0
            }]
        );
        assert_eq!(back.calc.text(), "2");

        std::fs::write(&p, b"{not json").unwrap();
        assert_eq!(Save::load(&p), Save::default());
        std::fs::write(&p, br#"{"calc":{"pieces":["1"],"angle":"Rad"}}"#).unwrap();
        let s = Save::load(&p);
        assert_eq!(
            (s.calc.text(), s.calc.angle, s.scientific),
            ("1".into(), Angle::Rad, false)
        );
        assert_eq!(Save::load(&d.path().join("none.json")), Save::default());
    }
}
