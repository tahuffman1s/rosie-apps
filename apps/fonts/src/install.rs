//! Installing and removing families in Rosie's user fonts folder.
//!
//! Files are downloaded to a dot folder inside the fonts folder (same filesystem), checked,
//! and only then renamed into place, so Rosie never sees half a family.

use crate::catalog::{Catalogue, Face, Family};
use crate::download::fetch_verified;
use crate::fontcheck;
use crate::net::{NetError, Transport};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Space kept free on top of the download.
pub const SPACE_MARGIN: u64 = 8 * 1024 * 1024;
pub const PARTIAL_DIR: &str = ".rosie-fonts-partial";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    Installed,
    /// Some of the family's files are present.
    Incomplete,
    /// Installed by us, but the catalogue now lists different files: an update.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    Net(NetError),
    Checksum { file: String },
    LowStorage { need: u64, free: u64 },
    BadFont { file: String, reason: String },
    Cancelled,
    Io(String),
}

impl InstallError {
    pub fn message(&self) -> String {
        match self {
            InstallError::Net(e) => e.message(),
            InstallError::Checksum { file } => {
                format!("{file} did not download correctly. Try again.")
            }
            InstallError::LowStorage { need, free } => format!(
                "Not enough space: needs {}, {} free. Delete some books or fonts and try again.",
                crate::fmt_size(*need),
                crate::fmt_size(*free)
            ),
            InstallError::BadFont { file, reason } => {
                format!("{file} is not a usable font: {reason}.")
            }
            InstallError::Cancelled => "Cancelled.".into(),
            InstallError::Io(e) => format!("Could not write the font files: {e}"),
        }
    }
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for InstallError {}

impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        InstallError::Io(e.to_string())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    families: BTreeMap<String, Record>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    version: u64,
    files: BTreeMap<String, String>,
}

/// Free bytes on the filesystem holding a path.
pub type FreeSpace = Box<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>;

pub struct Installer {
    /// `<books>/fonts`
    pub fonts_dir: PathBuf,
    /// `<fonts_dir>/.rosie-fonts-partial`
    pub partial_dir: PathBuf,
    /// `<app-data>/installed.json`
    pub state_file: PathBuf,
    /// Free bytes on the filesystem holding the path.
    pub free_space: FreeSpace,
    catalogue_version: AtomicU64,
}

/// statvfs `f_bavail * f_frsize` on the nearest existing ancestor of `path`.
pub fn statvfs_free(path: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let mut p = path;
    while !p.exists() {
        p = p
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no existing ancestor"))?;
    }
    let c = std::ffi::CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul in path"))?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

/// Every file a family lists, licence first, regular face last (the order they appear on disk).
fn ordered(f: &Family) -> Vec<(&str, &str, &str, u64)> {
    let mut v = vec![(
        f.licence_file.file.as_str(),
        f.licence_file.url.as_str(),
        f.licence_file.sha256.as_str(),
        f.licence_file.size,
    )];
    let mut fonts: Vec<_> = f.files.iter().collect();
    fonts.sort_by_key(|x| x.face == Face::Regular);
    v.extend(
        fonts
            .into_iter()
            .map(|x| (x.file.as_str(), x.url.as_str(), x.sha256.as_str(), x.size)),
    );
    v
}

impl Installer {
    pub fn new(books: &Path, app_data: &Path) -> Installer {
        let fonts_dir = books.join("fonts");
        Installer {
            partial_dir: fonts_dir.join(PARTIAL_DIR),
            fonts_dir,
            state_file: app_data.join("installed.json"),
            free_space: Box::new(statvfs_free),
            catalogue_version: AtomicU64::new(0),
        }
    }

    /// The catalogue version recorded with the next installs.
    pub fn set_catalogue_version(&self, v: u64) {
        self.catalogue_version.store(v, Ordering::Relaxed);
    }

    fn load(&self) -> State {
        fs::read(&self.state_file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, s: &State) -> io::Result<()> {
        if let Some(dir) = self.state_file.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.state_file.with_extension("json.tmp");
        let f = fs::File::create(&tmp)?;
        serde_json::to_writer(&f, s)?;
        f.sync_all()?;
        fs::rename(&tmp, &self.state_file)
    }

    fn part(&self, file: &str) -> PathBuf {
        self.partial_dir.join(format!("{file}.part"))
    }

    /// Looks at file sizes and the state file only; never hashes.
    pub fn status(&self, f: &Family) -> Status {
        let mut exist = 0;
        let mut right = 0;
        for ff in &f.files {
            if let Ok(m) = fs::metadata(self.fonts_dir.join(&ff.file)) {
                exist += 1;
                if m.len() == ff.size {
                    right += 1;
                }
            }
        }
        if exist == 0 {
            return Status::NotInstalled;
        }
        if let Some(rec) = self.load().families.get(&f.id) {
            if f.files
                .iter()
                .any(|ff| rec.files.get(&ff.file) != Some(&ff.sha256))
            {
                return Status::Changed;
            }
        }
        if right == f.files.len() {
            Status::Installed
        } else {
            Status::Incomplete
        }
    }

    pub fn install(
        &self,
        f: &Family,
        t: &dyn Transport,
        progress: &mut dyn FnMut(Progress),
        cancel: &AtomicBool,
    ) -> Result<(), InstallError> {
        fs::create_dir_all(&self.partial_dir)?;
        let files = ordered(f);
        let total: u64 = files.iter().map(|x| x.3).sum();

        let have: u64 = files
            .iter()
            .map(|x| {
                fs::metadata(self.part(x.0))
                    .map(|m| m.len().min(x.3))
                    .unwrap_or(0)
            })
            .sum();
        let need = (total - have) + SPACE_MARGIN;
        if let Ok(free) = (self.free_space)(&self.partial_dir) {
            if free < need {
                return Err(InstallError::LowStorage { need, free });
            }
        }

        let mut base = 0u64;
        for &(file, url, sha, size) in &files {
            let name = file.to_string();
            progress(Progress {
                done: base,
                total,
                file: name.clone(),
            });
            let r = fetch_verified(
                t,
                url,
                size,
                sha,
                &self.part(file),
                &mut |n| {
                    progress(Progress {
                        done: base + n,
                        total,
                        file: name.clone(),
                    })
                },
                cancel,
            );
            match r {
                Err(InstallError::LowStorage { need, .. }) => {
                    let free = (self.free_space)(&self.partial_dir).unwrap_or(0);
                    return Err(InstallError::LowStorage { need, free });
                }
                other => other?,
            }
            base += size;
        }

        for ff in &f.files {
            if let Err(reason) = fontcheck::check(&self.part(&ff.file)) {
                self.discard_partials(f);
                return Err(InstallError::BadFont {
                    file: ff.file.clone(),
                    reason,
                });
            }
        }

        for &(file, ..) in &files {
            fs::rename(self.part(file), self.fonts_dir.join(file))?;
        }
        fs::File::open(&self.fonts_dir).and_then(|d| d.sync_all())?;

        let mut st = self.load();
        st.families.insert(
            f.id.clone(),
            Record {
                version: self.catalogue_version.load(Ordering::Relaxed),
                files: f
                    .files
                    .iter()
                    .map(|x| (x.file.clone(), x.sha256.clone()))
                    .collect(),
            },
        );
        self.save(&st)?;
        Ok(())
    }

    /// Delete exactly the files the family lists; missing ones are fine.
    pub fn remove(&self, f: &Family) -> Result<(), InstallError> {
        let names = f
            .files
            .iter()
            .map(|x| x.file.as_str())
            .chain(std::iter::once(f.licence_file.file.as_str()));
        for n in names {
            match fs::remove_file(self.fonts_dir.join(n)) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.discard_partials(f);
        let mut st = self.load();
        if st.families.remove(&f.id).is_some() {
            self.save(&st)?;
        }
        Ok(())
    }

    pub fn discard_partials(&self, f: &Family) {
        for (file, ..) in ordered(f) {
            let _ = fs::remove_file(self.part(file));
        }
    }

    /// Delete `.part` files that belong to no file of `c`; returns how many.
    pub fn cleanup_stale_partials(&self, c: &Catalogue) -> usize {
        let keep: std::collections::HashSet<String> = c
            .families
            .iter()
            .flat_map(|f| ordered(f).into_iter().map(|x| format!("{}.part", x.0)))
            .collect();
        let mut n = 0;
        for e in fs::read_dir(&self.partial_dir)
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part") && !keep.contains(&name) && fs::remove_file(e.path()).is_ok()
            {
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Category, FontFile, LicenceFile};
    use crate::testutil::*;

    struct Fx {
        _d: tempfile::TempDir,
        inst: Installer,
        fam: Family,
        t: FakeTransport,
    }

    fn fixture(font: Option<Vec<u8>>) -> Fx {
        let d = tempfile::tempdir().unwrap();
        let books = d.path().join("books");
        let data = d.path().join("data");
        fs::create_dir_all(&books).unwrap();
        let inst = Installer::new(&books, &data);
        let font = font.unwrap_or_else(|| fs::read(bitter().unwrap()).unwrap());
        let licence = b"Open Font Licence text".to_vec();
        let t = FakeTransport::new();
        let mut files = vec![];
        for (face, file) in [
            (Face::Regular, "Zed-Regular.ttf"),
            (Face::Bold, "Zed-Bold.ttf"),
        ] {
            let mut data = font.clone();
            data.extend_from_slice(file.as_bytes()); // distinct bytes per file, still a font
            t.put(&format!("https://h/{file}"), data.clone());
            files.push(FontFile {
                face,
                file: file.into(),
                url: format!("https://h/{file}"),
                sha256: sha(&data),
                size: data.len() as u64,
            });
        }
        t.put("https://h/lic", licence.clone());
        let fam = Family {
            id: "zed".into(),
            name: "Zed".into(),
            category: Category::Serif,
            scripts: vec![],
            designer: String::new(),
            description: String::new(),
            licence: "OFL-1.1".into(),
            homepage: String::new(),
            licence_file: LicenceFile {
                file: "Zed-LICENSE.txt".into(),
                url: "https://h/lic".into(),
                sha256: sha(&licence),
                size: licence.len() as u64,
            },
            files,
            preview: None,
            sample: None,
        };
        Fx {
            _d: d,
            inst,
            fam,
            t,
        }
    }

    fn go(fx: &Fx) -> Result<(), InstallError> {
        fx.inst
            .install(&fx.fam, &fx.t, &mut |_| {}, &AtomicBool::new(false))
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn installs_via_partial_dir_and_tracks_status() {
        if bitter().is_none() {
            return;
        }
        let fx = fixture(None);
        assert_eq!(fx.inst.status(&fx.fam), Status::NotInstalled);
        let mut seen_non_dot = false;
        let mut last = None;
        let fonts = fx.inst.fonts_dir.clone();
        fx.inst
            .install(
                &fx.fam,
                &fx.t,
                &mut |p| {
                    // While downloading, fonts_dir holds nothing but the dot folder.
                    if listing(&fonts).iter().any(|n| !n.starts_with('.')) {
                        seen_non_dot = true;
                    }
                    last = Some(p);
                },
                &AtomicBool::new(false),
            )
            .unwrap();
        assert!(!seen_non_dot);
        let last = last.unwrap();
        assert_eq!(last.done, last.total);
        assert_eq!(last.total, fx.fam.total_size());
        assert_eq!(
            listing(&fx.inst.fonts_dir),
            [
                ".rosie-fonts-partial",
                "Zed-Bold.ttf",
                "Zed-LICENSE.txt",
                "Zed-Regular.ttf"
            ]
        );
        assert!(listing(&fx.inst.partial_dir).is_empty());
        assert_eq!(fx.inst.status(&fx.fam), Status::Installed);
        // The state file survives a reload.
        let again = Installer::new(
            fx.inst.fonts_dir.parent().unwrap(),
            fx.inst.state_file.parent().unwrap(),
        );
        assert_eq!(again.status(&fx.fam), Status::Installed);
        // A catalogue with a new hash is an update.
        let mut newer = fx.fam.clone();
        newer.files[0].sha256 = "0".repeat(64);
        assert_eq!(again.status(&newer), Status::Changed);
        // A missing file makes it incomplete.
        fs::remove_file(fx.inst.fonts_dir.join("Zed-Bold.ttf")).unwrap();
        assert_eq!(fx.inst.status(&fx.fam), Status::Incomplete);
    }

    #[test]
    fn failure_on_second_file_leaves_fonts_dir_untouched() {
        if bitter().is_none() {
            return;
        }
        let fx = fixture(None);
        // Order is licence, bold, regular: break the bold one.
        let mut bad = fs::read(bitter().unwrap()).unwrap();
        bad.extend_from_slice(b"Zed-Bold.ttf");
        bad[100] ^= 0xff;
        fx.t.put("https://h/Zed-Bold.ttf", bad);
        let r = go(&fx);
        assert_eq!(
            r,
            Err(InstallError::Checksum {
                file: "Zed-Bold.ttf".into()
            })
        );
        assert_eq!(listing(&fx.inst.fonts_dir), [".rosie-fonts-partial"]);
        assert_eq!(fx.inst.status(&fx.fam), Status::NotInstalled);
    }

    #[test]
    fn network_failure_keeps_parts_and_resumes() {
        if bitter().is_none() {
            return;
        }
        let fx = fixture(None);
        fx.t.fail("https://h/Zed-Regular.ttf", NetError::Offline);
        assert_eq!(go(&fx), Err(InstallError::Net(NetError::Offline)));
        assert_eq!(listing(&fx.inst.fonts_dir), [".rosie-fonts-partial"]);
        assert!(!listing(&fx.inst.partial_dir).is_empty());
        fx.t.clear_failures();
        go(&fx).unwrap();
        assert_eq!(fx.inst.status(&fx.fam), Status::Installed);
    }

    #[test]
    fn low_storage_refuses_before_downloading() {
        let mut fx = fixture(Some(blob(5000)));
        fx.inst.free_space = Box::new(|_| Ok(1024 * 1024));
        let r = go(&fx);
        match r {
            Err(InstallError::LowStorage { need, free }) => {
                assert_eq!(free, 1024 * 1024);
                assert_eq!(need, fx.fam.total_size() + SPACE_MARGIN);
            }
            other => panic!("{other:?}"),
        }
        assert!(fx.t.requests().is_empty());
        let m = InstallError::LowStorage {
            need: 12_900_000,
            free: 4_300_000,
        }
        .message();
        assert!(
            m.starts_with("Not enough space: needs 12.3 MB, 4.1 MB free."),
            "{m}"
        );
    }

    #[test]
    fn bad_font_with_valid_checksum_installs_nothing() {
        let fx = fixture(Some(blob(5000)));
        let r = go(&fx);
        assert!(matches!(r, Err(InstallError::BadFont { .. })), "{r:?}");
        assert_eq!(listing(&fx.inst.fonts_dir), [".rosie-fonts-partial"]);
        assert!(listing(&fx.inst.partial_dir).is_empty());
        assert_eq!(fx.inst.status(&fx.fam), Status::NotInstalled);
    }

    #[test]
    fn remove_deletes_exactly_the_family() {
        if bitter().is_none() {
            return;
        }
        let fx = fixture(None);
        go(&fx).unwrap();
        fs::write(fx.inst.fonts_dir.join("Other-Regular.ttf"), b"x").unwrap();
        fs::write(fx.inst.fonts_dir.join("Zed-Italic.ttf"), b"mine").unwrap();
        fx.inst.remove(&fx.fam).unwrap();
        assert_eq!(
            listing(&fx.inst.fonts_dir),
            [
                ".rosie-fonts-partial",
                "Other-Regular.ttf",
                "Zed-Italic.ttf"
            ]
        );
        assert_eq!(fx.inst.status(&fx.fam), Status::NotInstalled);
        fx.inst.remove(&fx.fam).unwrap(); // idempotent
        let again = Installer::new(
            fx.inst.fonts_dir.parent().unwrap(),
            fx.inst.state_file.parent().unwrap(),
        );
        assert!(again.load().families.is_empty());
    }

    #[test]
    fn stale_partials_are_cleaned() {
        let fx = fixture(Some(blob(100)));
        fs::create_dir_all(&fx.inst.partial_dir).unwrap();
        fs::write(fx.inst.partial_dir.join("Old-Regular.ttf.part"), b"x").unwrap();
        fs::write(fx.inst.partial_dir.join("Zed-Regular.ttf.part"), b"x").unwrap();
        let cat = Catalogue {
            format: 1,
            version: 1,
            generated: String::new(),
            families: vec![fx.fam.clone()],
            rejected: vec![],
        };
        assert_eq!(fx.inst.cleanup_stale_partials(&cat), 1);
        assert_eq!(listing(&fx.inst.partial_dir), ["Zed-Regular.ttf.part"]);
        fx.inst.discard_partials(&fx.fam);
        assert!(listing(&fx.inst.partial_dir).is_empty());
    }

    #[test]
    fn statvfs_reports_something() {
        let d = tempfile::tempdir().unwrap();
        assert!(statvfs_free(&d.path().join("not/yet/there")).unwrap() > 0);
    }
}
