//! Planned file operations: build a [`Plan`] (nothing touched), show [`Plan::describe`] for
//! confirmation, then [`Plan::execute`] with progress and cancellation.

use crate::listing::{human_size, tree_stats};
use crate::roots::Roots;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum Operation {
    Copy {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
    Move {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    },
    Rename {
        source: PathBuf,
        new_name: String,
    },
    Delete {
        sources: Vec<PathBuf>,
    },
    Mkdir {
        parent: PathBuf,
        name: String,
    },
}

/// What to do when a destination already exists. Directories merge; files follow the policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictPolicy {
    Skip,
    Overwrite,
    /// Keep both: the incoming one becomes "name (2).ext".
    Rename,
}

#[derive(Debug)]
pub enum PlanError {
    NothingToDo,
    Io(PathBuf, io::Error),
    OutsideRoots(PathBuf),
    /// Source is a storage root itself.
    IsRoot(PathBuf),
    IntoItself(PathBuf),
    InvalidName(String),
    Exists(PathBuf),
    SourceMissing(PathBuf),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::NothingToDo => write!(f, "nothing to do"),
            PlanError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            PlanError::OutsideRoots(p) => write!(f, "{} is outside the storage", p.display()),
            PlanError::IsRoot(p) => write!(f, "{} is a storage root", p.display()),
            PlanError::IntoItself(p) => write!(f, "cannot put {} inside itself", p.display()),
            PlanError::InvalidName(n) => write!(f, "invalid name \"{n}\""),
            PlanError::Exists(p) => write!(f, "{} already exists", p.display()),
            PlanError::SourceMissing(p) => write!(f, "{} does not exist", p.display()),
        }
    }
}
impl std::error::Error for PlanError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Copy,
    Move,
    Rename,
    Delete,
    Mkdir,
}

#[derive(Clone, Debug)]
pub struct PlanItem {
    pub src: PathBuf,
    /// Destination path (absent for delete).
    pub dst: Option<PathBuf>,
    pub is_dir: bool,
    pub bytes: u64,
    pub files: u64,
}

/// A destination that already exists.
#[derive(Clone, Debug)]
pub struct Conflict {
    pub src: PathBuf,
    pub dst: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Plan {
    kind: Kind,
    pub items: Vec<PlanItem>,
    pub conflicts: Vec<Conflict>,
    pub policy: ConflictPolicy,
    pub total_bytes: u64,
    pub total_files: u64,
    dest_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: u64,
    pub files_total: u64,
    pub current: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub bytes: u64,
    pub files: u64,
    pub skipped: u64,
    pub cancelled: bool,
    pub errors: Vec<(PathBuf, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && !n.contains('/') && !n.contains('\0')
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// "dir/name.ext" -> "dir/name (2).ext", first free number.
pub fn unique_name(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or(Path::new("/"));
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| parent.join(format!("{stem} ({n}){ext}")))
        .find(|p| !exists(p))
        .unwrap()
}

impl Plan {
    /// Validate and describe `op` without touching anything.
    pub fn new(roots: &Roots, op: Operation, policy: ConflictPolicy) -> Result<Plan, PlanError> {
        let mut plan = Plan {
            kind: Kind::Copy,
            items: vec![],
            conflicts: vec![],
            policy,
            total_bytes: 0,
            total_files: 0,
            dest_dir: None,
        };
        match op {
            Operation::Copy { sources, dest_dir } => {
                plan.transfer(roots, Kind::Copy, sources, dest_dir)?
            }
            Operation::Move { sources, dest_dir } => {
                plan.transfer(roots, Kind::Move, sources, dest_dir)?
            }
            Operation::Delete { sources } => {
                plan.kind = Kind::Delete;
                for s in sources {
                    let src = source(roots, &s)?;
                    plan.push(src, None);
                }
            }
            Operation::Rename {
                source: s,
                new_name,
            } => {
                plan.kind = Kind::Rename;
                if !valid_name(&new_name) {
                    return Err(PlanError::InvalidName(new_name));
                }
                let src = source(roots, &s)?;
                let dst = src.parent().unwrap_or(Path::new("/")).join(&new_name);
                roots
                    .check(&dst)
                    .map_err(|_| PlanError::OutsideRoots(dst.clone()))?;
                if dst != src && exists(&dst) {
                    return Err(PlanError::Exists(dst));
                }
                if dst != src {
                    plan.push(src, Some(dst));
                }
            }
            Operation::Mkdir { parent, name } => {
                plan.kind = Kind::Mkdir;
                if !valid_name(&name) {
                    return Err(PlanError::InvalidName(name));
                }
                let parent = roots
                    .check(&parent)
                    .map_err(|_| PlanError::OutsideRoots(parent.clone()))?;
                let dst = parent.join(&name);
                if exists(&dst) {
                    return Err(PlanError::Exists(dst));
                }
                plan.items.push(PlanItem {
                    src: dst.clone(),
                    dst: Some(dst),
                    is_dir: true,
                    bytes: 0,
                    files: 0,
                });
            }
        }
        if plan.items.is_empty() {
            return Err(PlanError::NothingToDo);
        }
        Ok(plan)
    }

    fn push(&mut self, src: PathBuf, dst: Option<PathBuf>) {
        let (bytes, files) = tree_stats(&src);
        self.total_bytes += bytes;
        self.total_files += files;
        self.items.push(PlanItem {
            is_dir: is_real_dir(&src),
            src,
            dst,
            bytes,
            files,
        });
    }

    fn transfer(
        &mut self,
        roots: &Roots,
        kind: Kind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    ) -> Result<(), PlanError> {
        self.kind = kind;
        let dest = roots
            .check(&dest_dir)
            .map_err(|_| PlanError::OutsideRoots(dest_dir.clone()))?;
        let dest_real = fs::canonicalize(&dest).map_err(|e| PlanError::Io(dest.clone(), e))?;
        if !dest_real.is_dir() {
            return Err(PlanError::Io(
                dest,
                io::Error::new(io::ErrorKind::NotADirectory, "not a directory"),
            ));
        }
        self.dest_dir = Some(dest_real.clone());
        for s in sources {
            let src = source(roots, &s)?;
            let name = src
                .file_name()
                .ok_or_else(|| PlanError::IsRoot(src.clone()))?;
            if is_real_dir(&src) {
                let src_real = fs::canonicalize(&src).map_err(|e| PlanError::Io(src.clone(), e))?;
                if dest_real.starts_with(&src_real) {
                    return Err(PlanError::IntoItself(src));
                }
            }
            let dst = dest_real.join(name);
            if dst == src {
                // Same place: a move is a no-op, a copy makes "name (2)".
                if kind == Kind::Move {
                    continue;
                }
                let alt = unique_name(&dst);
                self.push(src, Some(alt));
                continue;
            }
            self.push(src.clone(), Some(dst.clone()));
            self.find_conflicts(&src, &dst);
        }
        Ok(())
    }

    fn find_conflicts(&mut self, src: &Path, dst: &Path) {
        if !exists(dst) {
            return;
        }
        if is_real_dir(src) && is_real_dir(dst) {
            if let Ok(rd) = fs::read_dir(src) {
                for e in rd.flatten() {
                    self.find_conflicts(&e.path(), &dst.join(e.file_name()));
                }
            }
        } else {
            self.conflicts.push(Conflict {
                src: src.into(),
                dst: dst.into(),
            });
        }
    }

    /// Human-readable lines for the confirmation dialog.
    pub fn describe(&self) -> Vec<String> {
        let n = self.items.len();
        let first = |i: &PlanItem| {
            i.src
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let what = if n == 1 {
            format!("\"{}\"", first(&self.items[0]))
        } else {
            format!("{n} items")
        };
        let size = format!(
            "{} in {} file{}",
            human_size(self.total_bytes),
            self.total_files,
            if self.total_files == 1 { "" } else { "s" }
        );
        let to = self
            .dest_dir
            .as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let mut v = vec![match self.kind {
            Kind::Copy => format!("Copy {what} to {to}"),
            Kind::Move => format!("Move {what} to {to}"),
            Kind::Rename => format!(
                "Rename \"{}\" to \"{}\"",
                first(&self.items[0]),
                self.items[0]
                    .dst
                    .as_ref()
                    .and_then(|d| d.file_name())
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            Kind::Delete => format!("Delete {what} permanently"),
            Kind::Mkdir => format!("Create folder \"{}\"", first(&self.items[0])),
        }];
        if matches!(self.kind, Kind::Copy | Kind::Move | Kind::Delete) {
            v.push(size);
        }
        if !self.conflicts.is_empty() {
            let c = self.conflicts.len();
            let pol = match self.policy {
                ConflictPolicy::Skip => "they will be skipped",
                ConflictPolicy::Overwrite => "they will be overwritten",
                ConflictPolicy::Rename => "both will be kept (new one renamed)",
            };
            v.push(format!(
                "{c} name conflict{}: {pol}",
                if c == 1 { "" } else { "s" }
            ));
        }
        v
    }

    /// Run the plan. `progress` is called after every chunk and file. Errors on single files are
    /// collected in the report and the run continues; cancellation stops it (partial copies of
    /// the file being written are removed, finished work is kept).
    pub fn execute(&self, progress: &mut dyn FnMut(&Progress), cancel: &CancelToken) -> Report {
        let mut cx = Cx {
            p: Progress {
                bytes_total: self.total_bytes,
                files_total: self.total_files,
                ..Default::default()
            },
            cb: progress,
            cancel,
            report: Report::default(),
            policy: self.policy,
        };
        for it in &self.items {
            let r = match (self.kind, &it.dst) {
                (Kind::Copy, Some(d)) => cx.copy(&it.src, d, is_dup(&it.src, d)),
                (Kind::Move, Some(d)) => cx.mv(&it.src, d),
                (Kind::Rename, Some(d)) => fs::rename(&it.src, d)
                    .map(|_| cx.advance(it.bytes, it.files))
                    .map_err(Fail::Io),
                (Kind::Mkdir, Some(d)) => fs::create_dir(d).map_err(Fail::Io),
                (Kind::Delete, _) => cx.remove(&it.src),
                _ => Ok(()),
            };
            match r {
                Ok(()) => {}
                Err(Fail::Cancelled) => {
                    cx.report.cancelled = true;
                    break;
                }
                Err(Fail::Io(e)) => cx.report.errors.push((it.src.clone(), e.to_string())),
            }
        }
        cx.report
    }
}

/// A copy whose destination is "<src> (n)" in the same directory: never a conflict.
fn is_dup(src: &Path, dst: &Path) -> bool {
    src.parent() == dst.parent() && !exists(dst)
}

fn source(roots: &Roots, s: &Path) -> Result<PathBuf, PlanError> {
    let p = roots
        .check(s)
        .map_err(|_| PlanError::OutsideRoots(s.into()))?;
    if roots.all().iter().any(|r| r.path == p) || p.parent().is_none() {
        return Err(PlanError::IsRoot(p));
    }
    if !exists(&p) {
        return Err(PlanError::SourceMissing(p));
    }
    Ok(p)
}

enum Fail {
    Cancelled,
    Io(io::Error),
}
impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Fail::Io(e)
    }
}

struct Cx<'a> {
    p: Progress,
    cb: &'a mut dyn FnMut(&Progress),
    cancel: &'a CancelToken,
    report: Report,
    policy: ConflictPolicy,
}

const CHUNK: usize = 64 * 1024;

fn is_exdev(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(18)
}

impl Cx<'_> {
    fn check(&self) -> Result<(), Fail> {
        if self.cancel.is_cancelled() {
            Err(Fail::Cancelled)
        } else {
            Ok(())
        }
    }

    fn advance(&mut self, bytes: u64, files: u64) {
        self.p.bytes_done += bytes;
        self.p.files_done += files;
        self.report.bytes += bytes;
        self.report.files += files;
        (self.cb)(&self.p);
    }

    fn skip(&mut self, src: &Path) {
        let (b, f) = tree_stats(src);
        self.p.bytes_done += b;
        self.p.files_done += f;
        self.report.skipped += f.max(1);
        (self.cb)(&self.p);
    }

    /// Resolve an existing destination per policy. `Ok(None)` = skip; `Ok(Some(d))` = write to d.
    fn resolve_conflict(&mut self, src: &Path, dst: &Path) -> Result<Option<PathBuf>, Fail> {
        match self.policy {
            ConflictPolicy::Skip => {
                self.skip(src);
                Ok(None)
            }
            ConflictPolicy::Overwrite => {
                remove_quiet(dst)?;
                Ok(Some(dst.into()))
            }
            ConflictPolicy::Rename => Ok(Some(unique_name(dst))),
        }
    }

    fn children(dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut v: Vec<_> = fs::read_dir(dir)?.flatten().map(|e| e.path()).collect();
        v.sort();
        Ok(v)
    }

    fn copy(&mut self, src: &Path, dst: &Path, dup: bool) -> Result<(), Fail> {
        self.check()?;
        let mut dst = dst.to_path_buf();
        if exists(&dst) && !dup {
            if is_real_dir(src) && is_real_dir(&dst) {
                for c in Self::children(src)? {
                    let d = dst.join(c.file_name().unwrap());
                    self.copy_child(&c, &d)?;
                }
                return Ok(());
            }
            match self.resolve_conflict(src, &dst)? {
                Some(d) => dst = d,
                None => return Ok(()),
            }
        }
        let m = fs::symlink_metadata(src)?;
        self.p.current = src.into();
        if m.is_dir() {
            fs::create_dir(&dst)?;
            for c in Self::children(src)? {
                let d = dst.join(c.file_name().unwrap());
                self.copy_child(&c, &d)?;
            }
            let _ = fs::set_permissions(&dst, m.permissions());
        } else if m.file_type().is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(src)?, &dst)?;
            self.advance(0, 1);
        } else {
            self.copy_file(src, &dst)?;
        }
        Ok(())
    }

    /// Child failures are recorded, not fatal (cancel still propagates).
    fn copy_child(&mut self, src: &Path, dst: &Path) -> Result<(), Fail> {
        match self.copy(src, dst, false) {
            Err(Fail::Io(e)) => {
                self.report.errors.push((src.into(), e.to_string()));
                Ok(())
            }
            r => r,
        }
    }

    fn copy_file(&mut self, src: &Path, dst: &Path) -> Result<(), Fail> {
        let mut r = fs::File::open(src)?;
        let mut w = fs::File::create_new(dst)?;
        let mut buf = vec![0u8; CHUNK];
        let res: Result<(), Fail> = (|| loop {
            self.check()?;
            let n = r.read(&mut buf)?;
            if n == 0 {
                break Ok(());
            }
            w.write_all(&buf[..n])?;
            self.p.bytes_done += n as u64;
            self.report.bytes += n as u64;
            (self.cb)(&self.p);
        })();
        drop(w);
        match res {
            Ok(()) => {
                let _ = fs::set_permissions(dst, r.metadata()?.permissions());
                self.p.files_done += 1;
                self.report.files += 1;
                (self.cb)(&self.p);
                Ok(())
            }
            Err(e) => {
                let _ = fs::remove_file(dst);
                Err(e)
            }
        }
    }

    fn mv(&mut self, src: &Path, dst: &Path) -> Result<(), Fail> {
        self.check()?;
        let mut dst = dst.to_path_buf();
        if exists(&dst) {
            if is_real_dir(src) && is_real_dir(&dst) {
                for c in Self::children(src)? {
                    let d = dst.join(c.file_name().unwrap());
                    match self.mv(&c, &d) {
                        Err(Fail::Io(e)) => self.report.errors.push((c, e.to_string())),
                        Err(Fail::Cancelled) => return Err(Fail::Cancelled),
                        Ok(()) => {}
                    }
                }
                let _ = fs::remove_dir(src); // only if everything moved
                return Ok(());
            }
            match self.resolve_conflict(src, &dst)? {
                Some(d) => dst = d,
                None => return Ok(()),
            }
        }
        let (bytes, files) = tree_stats(src);
        self.p.current = src.into();
        match fs::rename(src, &dst) {
            Ok(()) => {
                self.advance(bytes, files);
                Ok(())
            }
            Err(e) if is_exdev(&e) => {
                // Across filesystems: copy into the free destination, then delete the source.
                let before = self.report.errors.len();
                let r = self.copy(src, &dst, false);
                if r.is_err() || self.report.errors.len() != before {
                    let _ = remove_quiet(&dst);
                    return match r {
                        Ok(()) => Err(Fail::Io(io::Error::other("copy failed; source kept"))),
                        e => e,
                    };
                }
                remove_quiet(src)?;
                Ok(())
            }
            Err(e) => Err(Fail::Io(e)),
        }
    }

    fn remove(&mut self, path: &Path) -> Result<(), Fail> {
        self.check()?;
        let m = fs::symlink_metadata(path)?;
        self.p.current = path.into();
        if m.is_dir() {
            for c in Self::children(path)? {
                match self.remove(&c) {
                    Err(Fail::Io(e)) => self.report.errors.push((c, e.to_string())),
                    r => r?,
                }
            }
            fs::remove_dir(path)?;
        } else {
            fs::remove_file(path)?;
            self.advance(m.len(), 1);
        }
        Ok(())
    }
}

fn remove_quiet(p: &Path) -> io::Result<()> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p),
        Ok(_) => fs::remove_file(p),
        Err(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct T {
        _d: tempfile::TempDir,
        p: PathBuf,
        roots: Roots,
    }

    fn t() -> T {
        let d = tempfile::tempdir().unwrap();
        let p = fs::canonicalize(d.path()).unwrap();
        fs::create_dir(p.join("r")).unwrap();
        let roots = Roots::new([("r", p.join("r"))]);
        let p = p.join("r");
        T { _d: d, p, roots }
    }

    fn run(t: &T, op: Operation, pol: ConflictPolicy) -> Report {
        Plan::new(&t.roots, op, pol)
            .unwrap()
            .execute(&mut |_| {}, &CancelToken::new())
    }
    fn w(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }
    fn rd(p: &Path) -> String {
        fs::read_to_string(p).unwrap()
    }

    #[test]
    fn copy_dir_and_describe() {
        let t = t();
        w(&t.p.join("a/x"), "12345");
        w(&t.p.join("a/s/y"), "123");
        fs::create_dir(t.p.join("d")).unwrap();
        let op = Operation::Copy {
            sources: vec![t.p.join("a")],
            dest_dir: t.p.join("d"),
        };
        let plan = Plan::new(&t.roots, op.clone(), ConflictPolicy::Skip).unwrap();
        assert_eq!((plan.total_bytes, plan.total_files), (8, 2));
        assert_eq!(plan.describe()[1], "8 B in 2 files");
        let mut last = Progress::default();
        let r = plan.execute(&mut |p| last = p.clone(), &CancelToken::new());
        assert_eq!((r.files, r.bytes), (2, 8));
        assert_eq!((last.bytes_done, last.files_done), (8, 2));
        assert_eq!(rd(&t.p.join("d/a/s/y")), "123");
        assert!(t.p.join("a/x").exists());
    }

    #[test]
    fn conflicts_policies() {
        let t = t();
        w(&t.p.join("src/f.txt"), "new");
        w(&t.p.join("dst/f.txt"), "old");
        let op = || Operation::Copy {
            sources: vec![t.p.join("src/f.txt")],
            dest_dir: t.p.join("dst"),
        };
        let plan = Plan::new(&t.roots, op(), ConflictPolicy::Skip).unwrap();
        assert_eq!(plan.conflicts.len(), 1);
        assert!(plan.describe()[2].contains("skipped"));
        let r = run(&t, op(), ConflictPolicy::Skip);
        assert_eq!((r.skipped, rd(&t.p.join("dst/f.txt")).as_str()), (1, "old"));
        run(&t, op(), ConflictPolicy::Rename);
        assert_eq!(rd(&t.p.join("dst/f (2).txt")), "new");
        run(&t, op(), ConflictPolicy::Rename);
        assert_eq!(rd(&t.p.join("dst/f (3).txt")), "new");
        run(&t, op(), ConflictPolicy::Overwrite);
        assert_eq!(rd(&t.p.join("dst/f.txt")), "new");
    }

    #[test]
    fn directories_merge() {
        let t = t();
        w(&t.p.join("src/a/1"), "s1");
        w(&t.p.join("src/a/2"), "s2");
        w(&t.p.join("dst/a/2"), "d2");
        w(&t.p.join("dst/a/3"), "d3");
        let op = Operation::Move {
            sources: vec![t.p.join("src/a")],
            dest_dir: t.p.join("dst"),
        };
        let plan = Plan::new(&t.roots, op.clone(), ConflictPolicy::Skip).unwrap();
        assert_eq!(plan.conflicts.len(), 1);
        run(&t, op, ConflictPolicy::Skip);
        assert_eq!(rd(&t.p.join("dst/a/1")), "s1");
        assert_eq!(rd(&t.p.join("dst/a/2")), "d2");
        assert_eq!(rd(&t.p.join("dst/a/3")), "d3");
        assert!(t.p.join("src/a/2").exists(), "skipped file stays at source");
    }

    #[test]
    fn move_rename_delete_mkdir() {
        let t = t();
        w(&t.p.join("a/f"), "x");
        fs::create_dir(t.p.join("b")).unwrap();
        let r = run(
            &t,
            Operation::Move {
                sources: vec![t.p.join("a")],
                dest_dir: t.p.join("b"),
            },
            ConflictPolicy::Skip,
        );
        assert!(r.errors.is_empty() && !t.p.join("a").exists());
        assert!(t.p.join("b/a/f").exists());
        run(
            &t,
            Operation::Rename {
                source: t.p.join("b/a"),
                new_name: "c".into(),
            },
            ConflictPolicy::Skip,
        );
        assert!(t.p.join("b/c/f").exists());
        run(
            &t,
            Operation::Mkdir {
                parent: t.p.join("b"),
                name: "n".into(),
            },
            ConflictPolicy::Skip,
        );
        assert!(t.p.join("b/n").is_dir());
        let plan = Plan::new(
            &t.roots,
            Operation::Delete {
                sources: vec![t.p.join("b")],
            },
            ConflictPolicy::Skip,
        )
        .unwrap();
        assert_eq!(plan.describe()[0], "Delete \"b\" permanently");
        let r = plan.execute(&mut |_| {}, &CancelToken::new());
        assert_eq!(r.files, 1);
        assert!(!t.p.join("b").exists());
    }

    #[test]
    fn refusals() {
        let t = t();
        w(&t.p.join("a/f"), "x");
        w(&t.p.join("a/sub/g"), "x");
        let e = |op| Plan::new(&t.roots, op, ConflictPolicy::Skip).unwrap_err();
        assert!(matches!(
            e(Operation::Copy {
                sources: vec![t.p.join("a")],
                dest_dir: t.p.join("a/sub")
            }),
            PlanError::IntoItself(_)
        ));
        assert!(matches!(
            e(Operation::Move {
                sources: vec![t.p.join("a")],
                dest_dir: t.p.join("a")
            }),
            PlanError::IntoItself(_)
        ));
        assert!(matches!(
            e(Operation::Copy {
                sources: vec![t.p.join("a/f")],
                dest_dir: t.p.join("../..")
            }),
            PlanError::OutsideRoots(_)
        ));
        assert!(matches!(
            e(Operation::Copy {
                sources: vec![t.p.join("../x")],
                dest_dir: t.p.join("a")
            }),
            PlanError::OutsideRoots(_)
        ));
        assert!(matches!(
            e(Operation::Delete {
                sources: vec![t.p.clone()]
            }),
            PlanError::IsRoot(_)
        ));
        assert!(matches!(
            e(Operation::Rename {
                source: t.p.join("a/f"),
                new_name: "x/y".into()
            }),
            PlanError::InvalidName(_)
        ));
        assert!(matches!(
            e(Operation::Rename {
                source: t.p.join("a/f"),
                new_name: "sub".into()
            }),
            PlanError::Exists(_)
        ));
        assert!(matches!(
            e(Operation::Mkdir {
                parent: t.p.join("a"),
                name: "sub".into()
            }),
            PlanError::Exists(_)
        ));
        assert!(matches!(
            e(Operation::Delete {
                sources: vec![t.p.join("zz")]
            }),
            PlanError::SourceMissing(_)
        ));
        assert!(matches!(
            e(Operation::Delete { sources: vec![] }),
            PlanError::NothingToDo
        ));
    }

    #[test]
    fn copy_onto_self_makes_duplicate_and_move_is_noop() {
        let t = t();
        w(&t.p.join("a.txt"), "x");
        run(
            &t,
            Operation::Copy {
                sources: vec![t.p.join("a.txt")],
                dest_dir: t.p.clone(),
            },
            ConflictPolicy::Overwrite,
        );
        assert_eq!(rd(&t.p.join("a.txt")), "x");
        assert_eq!(rd(&t.p.join("a (2).txt")), "x");
        let e = Plan::new(
            &t.roots,
            Operation::Move {
                sources: vec![t.p.join("a.txt")],
                dest_dir: t.p.clone(),
            },
            ConflictPolicy::Skip,
        );
        assert!(matches!(e, Err(PlanError::NothingToDo)));
    }

    #[test]
    fn cancel_removes_partial() {
        let t = t();
        w(&t.p.join("big"), &"x".repeat(CHUNK * 4));
        fs::create_dir(t.p.join("d")).unwrap();
        let plan = Plan::new(
            &t.roots,
            Operation::Copy {
                sources: vec![t.p.join("big")],
                dest_dir: t.p.join("d"),
            },
            ConflictPolicy::Skip,
        )
        .unwrap();
        let c = CancelToken::new();
        let c2 = c.clone();
        let r = plan.execute(
            &mut |p| {
                if p.bytes_done >= CHUNK as u64 {
                    c2.cancel()
                }
            },
            &c,
        );
        assert!(r.cancelled);
        assert!(!t.p.join("d/big").exists());
        assert!(t.p.join("big").exists());
    }

    #[test]
    fn symlinks_copied_as_links() {
        let t = t();
        w(&t.p.join("a/f"), "x");
        std::os::unix::fs::symlink("f", t.p.join("a/l")).unwrap();
        fs::create_dir(t.p.join("d")).unwrap();
        run(
            &t,
            Operation::Copy {
                sources: vec![t.p.join("a")],
                dest_dir: t.p.join("d"),
            },
            ConflictPolicy::Skip,
        );
        assert_eq!(
            fs::read_link(t.p.join("d/a/l")).unwrap(),
            PathBuf::from("f")
        );
    }

    #[test]
    fn cross_filesystem_move_falls_back() {
        // /dev/shm is normally a different filesystem from the temp dir; skip if not.
        use std::os::unix::fs::MetadataExt;
        let shm = Path::new("/dev/shm");
        let a = tempfile::tempdir_in(shm).ok();
        let b = tempfile::tempdir().unwrap();
        let Some(a) = a else { return };
        if fs::metadata(a.path()).unwrap().dev() == fs::metadata(b.path()).unwrap().dev() {
            return;
        }
        let (pa, pb) = (
            fs::canonicalize(a.path()).unwrap(),
            fs::canonicalize(b.path()).unwrap(),
        );
        let roots = Roots::new([("a", pa.clone()), ("b", pb.clone())]);
        w(&pa.join("d/f"), "data");
        let plan = Plan::new(
            &roots,
            Operation::Move {
                sources: vec![pa.join("d")],
                dest_dir: pb.clone(),
            },
            ConflictPolicy::Skip,
        )
        .unwrap();
        let r = plan.execute(&mut |_| {}, &CancelToken::new());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(rd(&pb.join("d/f")), "data");
        assert!(!pa.join("d").exists());
    }
}
