//! Storage roots, path confinement and free/total space.
//!
//! Defaults: internal storage `/mnt/ext1` (eros: `EROS_DATA_ROOT`, the books partition) and the
//! SD card `/mnt/ext2` (`EROS_SD_ROOT`). Neither the eros rootfs nor Rosie names an SD mount
//! yet, so `/mnt/ext2` is a PocketBook-convention guess; override it via the environment or
//! build [`Roots`] explicitly.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub label: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct Roots {
    roots: Vec<Root>,
}

impl Roots {
    /// Roots from explicit (label, path) pairs. Paths are canonicalised when they exist.
    pub fn new<I, S, P>(roots: I) -> Roots
    where
        I: IntoIterator<Item = (S, P)>,
        S: Into<String>,
        P: Into<PathBuf>,
    {
        Roots {
            roots: roots
                .into_iter()
                .map(|(l, p)| {
                    let p: PathBuf = p.into();
                    Root { label: l.into(), path: std::fs::canonicalize(&p).unwrap_or(p) }
                })
                .collect(),
        }
    }

    /// Internal storage and SD card from the environment (see module docs).
    pub fn from_env() -> Roots {
        Roots::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Roots {
        let internal = get("EROS_DATA_ROOT").unwrap_or_else(|| "/mnt/ext1".into());
        let sd = get("EROS_SD_ROOT").unwrap_or_else(|| "/mnt/ext2".into());
        Roots::new([("Internal storage", internal), ("SD card", sd)])
    }

    /// All configured roots.
    pub fn all(&self) -> &[Root] {
        &self.roots
    }

    /// Configured roots whose directory exists (an absent SD card is simply not offered).
    pub fn available(&self) -> Vec<&Root> {
        self.roots.iter().filter(|r| r.path.is_dir()).collect()
    }

    /// The root containing `path` (after resolving `..` and symlinks of its parent).
    pub fn root_of(&self, path: &Path) -> Option<&Root> {
        let p = resolve_leaf(path).ok()?;
        self.roots.iter().filter(|r| p.starts_with(&r.path)).max_by_key(|r| r.path.as_os_str().len())
    }

    /// Resolve `path` for use: absolute, `..` removed, symlinks in the parent chain resolved
    /// (the final component is kept as is, so a symlink can be deleted or moved itself).
    /// Fails with `PermissionDenied` if the result is outside every root.
    pub fn check(&self, path: &Path) -> io::Result<PathBuf> {
        let p = resolve_leaf(path)?;
        if self.roots.iter().any(|r| p.starts_with(&r.path)) {
            Ok(p)
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is outside the storage roots", path.display()),
            ))
        }
    }

    pub fn is_root(&self, path: &Path) -> bool {
        match std::fs::canonicalize(path) {
            Ok(c) => self.roots.iter().any(|r| r.path == c),
            Err(_) => false,
        }
    }

    /// Parent of `path` for "up" navigation, or `None` at a root.
    pub fn parent(&self, path: &Path) -> Option<PathBuf> {
        let p = self.check(path).ok()?;
        if self.roots.iter().any(|r| r.path == p) {
            return None;
        }
        p.parent().map(Path::to_path_buf)
    }
}

/// Fully resolve all but the last component.
fn resolve_leaf(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path must be absolute"));
    }
    let name = match path.components().next_back() {
        Some(Component::Normal(n)) => Some(n.to_os_string()),
        _ => None,
    };
    match name {
        Some(n) => {
            let parent = path.parent().unwrap_or(Path::new("/"));
            Ok(normalize(parent).join(n))
        }
        None => Ok(normalize(path)),
    }
}

/// Resolve `..` and symlinks step by step; components that do not exist are kept lexically.
fn normalize(path: &Path) -> PathBuf {
    let mut cur = PathBuf::from("/");
    for c in path.components() {
        match c {
            Component::Normal(n) => {
                cur.push(n);
                if let Ok(m) = std::fs::symlink_metadata(&cur) {
                    if m.file_type().is_symlink() {
                        if let Ok(r) = std::fs::canonicalize(&cur) {
                            cur = r;
                        }
                    }
                }
            }
            Component::ParentDir => {
                cur.pop();
            }
            _ => {}
        }
    }
    cur
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    /// Free to root.
    pub free: u64,
    /// Free to unprivileged users.
    pub available: u64,
}

impl Space {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
    /// Used fraction 0.0..=1.0 (for a bar).
    pub fn used_fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.used() as f32 / self.total as f32
        }
    }
}

/// Free/total space of the filesystem holding `path` (statvfs).
pub fn space(path: &Path) -> io::Result<Space> {
    let c = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul in path"))?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: c is a valid C string and s a valid out-pointer.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let bs = s.f_frsize as u64;
    Ok(Space {
        total: s.f_blocks as u64 * bs,
        free: s.f_bfree as u64 * bs,
        available: s.f_bavail as u64 * bs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_defaults_and_override() {
        let r = Roots::from_lookup(|_| None);
        assert_eq!(r.all()[0].path, PathBuf::from("/mnt/ext1"));
        assert_eq!(r.all()[1].path, PathBuf::from("/mnt/ext2"));
        let r = Roots::from_lookup(|k| (k == "EROS_SD_ROOT").then(|| "/x/sd".to_string()));
        assert_eq!(r.all()[1].path, PathBuf::from("/x/sd"));
    }

    #[test]
    fn confinement() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let out = d.path().join("out");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let r = Roots::new([("A", a.clone())]);
        let a = std::fs::canonicalize(a).unwrap();
        assert!(r.check(&a.join("x/y")).is_ok());
        assert!(r.check(&a.join("../out/f")).is_err());
        assert!(r.check(&out).is_err());
        std::os::unix::fs::symlink(&out, a.join("link")).unwrap();
        assert!(r.check(&a.join("link/f")).is_err());
        // the link itself is addressable
        assert!(r.check(&a.join("link")).is_ok());
        assert!(r.is_root(&a));
        assert!(r.parent(&a).is_none());
        assert_eq!(r.parent(&a.join("x")).unwrap(), a);
        assert!(r.root_of(&a.join("q")).is_some());
    }

    #[test]
    fn space_works() {
        let d = tempfile::tempdir().unwrap();
        let s = space(d.path()).unwrap();
        assert!(s.total > 0 && s.free <= s.total);
        assert!(s.used_fraction() <= 1.0);
        assert!(space(&d.path().join("nope")).is_err());
    }
}
