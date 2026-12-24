//! Cut/copy then paste.

use crate::op::{ConflictPolicy, Operation, Plan, PlanError, Report};
use crate::roots::Roots;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipMode {
    Copy,
    Cut,
}

#[derive(Clone, Debug, Default)]
pub struct Clipboard {
    content: Option<(ClipMode, Vec<PathBuf>)>,
}

impl Clipboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the clipboard content. An empty selection clears it.
    pub fn set(&mut self, mode: ClipMode, paths: Vec<PathBuf>) {
        self.content = if paths.is_empty() {
            None
        } else {
            Some((mode, paths))
        };
    }

    pub fn clear(&mut self) {
        self.content = None;
    }

    pub fn is_empty(&self) -> bool {
        self.content.is_none()
    }

    pub fn mode(&self) -> Option<ClipMode> {
        self.content.as_ref().map(|c| c.0)
    }

    pub fn paths(&self) -> &[PathBuf] {
        self.content.as_ref().map_or(&[], |c| &c.1)
    }

    /// True if `path` is cut (the UI can draw it dimmed).
    pub fn is_cut(&self, path: &Path) -> bool {
        matches!(&self.content, Some((ClipMode::Cut, v)) if v.iter().any(|p| p == path))
    }

    /// Plan pasting into `dest_dir`. Does not consume the clipboard; call [`Self::finished`]
    /// after executing.
    pub fn paste(
        &self,
        roots: &Roots,
        dest_dir: &Path,
        policy: ConflictPolicy,
    ) -> Result<Plan, PlanError> {
        let (mode, paths) = self.content.as_ref().ok_or(PlanError::NothingToDo)?;
        let op = match mode {
            ClipMode::Copy => Operation::Copy {
                sources: paths.clone(),
                dest_dir: dest_dir.into(),
            },
            ClipMode::Cut => Operation::Move {
                sources: paths.clone(),
                dest_dir: dest_dir.into(),
            },
        };
        Plan::new(roots, op, policy)
    }

    /// Call with the result of executing a pasted plan: a completed cut empties the clipboard
    /// (the files moved); a copy stays pasteable. A cancelled or failed cut keeps it.
    pub fn finished(&mut self, report: &Report) {
        if self.mode() == Some(ClipMode::Cut) && !report.cancelled && report.errors.is_empty() {
            self.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::op::CancelToken;
    use std::fs;

    #[test]
    fn copy_then_cut_paste() {
        let d = tempfile::tempdir().unwrap();
        let p = std::fs::canonicalize(d.path()).unwrap();
        fs::create_dir(p.join("src")).unwrap();
        fs::create_dir(p.join("dst")).unwrap();
        fs::write(p.join("src/a"), "A").unwrap();
        let roots = Roots::new([("t", p.clone())]);
        let mut cb = Clipboard::new();
        assert!(matches!(
            cb.paste(&roots, &p.join("dst"), ConflictPolicy::Skip),
            Err(PlanError::NothingToDo)
        ));
        cb.set(ClipMode::Copy, vec![p.join("src/a")]);
        let plan = cb
            .paste(&roots, &p.join("dst"), ConflictPolicy::Skip)
            .unwrap();
        let r = plan.execute(&mut |_| {}, &CancelToken::new());
        cb.finished(&r);
        assert!(p.join("src/a").exists() && p.join("dst/a").exists());
        assert!(!cb.is_empty());

        cb.set(ClipMode::Cut, vec![p.join("src/a")]);
        assert!(cb.is_cut(&p.join("src/a")));
        let plan = cb
            .paste(&roots, &p.join("dst"), ConflictPolicy::Rename)
            .unwrap();
        let r = plan.execute(&mut |_| {}, &CancelToken::new());
        cb.finished(&r);
        assert!(!p.join("src/a").exists());
        assert!(p.join("dst/a (2)").exists());
        assert!(cb.is_empty());
    }
}
