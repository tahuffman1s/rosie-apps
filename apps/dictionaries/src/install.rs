//! Install and remove dictionaries under the reader's folder.
//!
//! Layout (Rosie's reader finds `.ifo` files up to two levels below `<books>/dictionaries`):
//!
//! ```text
//! <books>/dictionaries/<id>/<id>.ifo .idx .dict [.syn]      the dictionary (StarDict, plain)
//!                           COPYING, copyright, README ...   licence files from the source
//!                           ABOUT.txt                        source, licence, attribution
//!                           installed.json                   what this app installed (Record)
//! <app-data>/downloads/<id>-<edition>.<ext>[.part]           downloads (resumable)
//! <app-data>/staging/<id>/                                   an install being built
//! <app-data>/trash/                                          folders being deleted
//! ```
//!
//! The data file is installed as a plain `.dict` (dictzip and dictd data are decompressed),
//! because Rosie's reader up to and including eros 0.2.0 cannot inflate real dictzip chunks
//! (they end with a full flush, not a final block). A plain `.dict` also reads fastest on the
//! slow CPU; the cost is space (sizes are shown before every download).
//!
//! An install is built completely in `staging`, checked by opening it with the reader's own
//! StarDict code and looking up the entry's sample word, and only then renamed into place
//! (the old version, if any, is renamed away first and deleted last). Staging and the
//! dictionaries folder are on the same volume on eros (`/mnt/ext1`), so the renames are
//! atomic; if they are not (a sim setup), staging moves to `<dicts>/.<id>.tmp`.

use crate::catalog::{Catalogue, Entry};
use crate::download::{self, DownloadError, SPACE_MARGIN};
use crate::net::Transport;
use crate::unpack::{self, UnpackError};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const RECORD: &str = "installed.json";
pub const ABOUT: &str = "ABOUT.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// `<books>/dictionaries`
    pub dicts: PathBuf,
    /// The app's data folder.
    pub data: PathBuf,
}

impl Paths {
    pub fn new(books: &Path, data: &Path) -> Paths {
        Paths {
            dicts: books.join("dictionaries"),
            data: data.to_path_buf(),
        }
    }
    pub fn downloads(&self) -> PathBuf {
        self.data.join("downloads")
    }
    fn staging_root(&self) -> PathBuf {
        self.data.join("staging")
    }
    fn trash_root(&self) -> PathBuf {
        self.data.join("trash")
    }
    pub fn dir(&self, id: &str) -> PathBuf {
        self.dicts.join(id)
    }
    /// Whether the data folder and the dictionaries folder are on one filesystem.
    fn same_volume(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        let dev = |p: &Path| {
            existing_ancestor(p)
                .and_then(|a| fs::metadata(a).ok())
                .map(|m| m.dev())
        };
        matches!((dev(&self.data), dev(&self.dicts)), (Some(a), Some(b)) if a == b)
    }
}

fn existing_ancestor(p: &Path) -> Option<&Path> {
    p.ancestors().find(|a| a.exists())
}

/// What the app installed, saved as `installed.json` beside the dictionary.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
    pub source: String,
    pub edition: String,
    pub licence: String,
    pub licence_url: String,
    pub attribution: String,
    #[serde(default)]
    pub homepage: String,
    pub url: String,
    pub sha256: String,
    pub words: u64,
    /// Bytes on disk.
    pub bytes: u64,
    /// The `.ifo` file name.
    pub ifo: String,
    #[serde(default)]
    pub sample: String,
    /// Licence and readme files that came with the dictionary.
    #[serde(default)]
    pub docs: Vec<String>,
}

/// A dictionary found in the dictionaries folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub dir: PathBuf,
    /// The `.ifo` files inside (normally one).
    pub ifos: Vec<PathBuf>,
    /// Present for dictionaries this app installed.
    pub record: Option<Record>,
}

impl Installed {
    pub fn id(&self) -> String {
        self.record
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_else(|| {
                self.dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
    }
}

/// Everything in `<books>/dictionaries`: folders holding `.ifo` files (two levels, as the
/// reader looks) and loose `.ifo` files at the top. Dot folders are scratch and skipped.
pub fn installed(paths: &Paths) -> Vec<Installed> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(&paths.dicts) else {
        return out;
    };
    let mut loose = Vec::new();
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            let mut ifos = Vec::new();
            collect_ifos(&p, 1, &mut ifos);
            ifos.sort();
            let record = fs::read(p.join(RECORD))
                .ok()
                .and_then(|b| serde_json::from_slice::<Record>(&b).ok())
                .filter(|r| r.id == name);
            if !ifos.is_empty() || record.is_some() {
                out.push(Installed {
                    dir: p,
                    ifos,
                    record,
                });
            }
        } else if is_ifo(&p) {
            loose.push(p);
        }
    }
    for ifo in loose {
        out.push(Installed {
            dir: paths.dicts.clone(),
            ifos: vec![ifo],
            record: None,
        });
    }
    out
}

fn is_ifo(p: &Path) -> bool {
    p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ifo"))
}

fn collect_ifos(d: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 && !e.file_name().to_string_lossy().starts_with('.') {
                collect_ifos(&p, depth - 1, out);
            }
        } else if is_ifo(&p) {
            out.push(p);
        }
    }
}

/// The install record of `id`, if this app installed it.
pub fn record(paths: &Paths, id: &str) -> Option<Record> {
    let b = fs::read(paths.dir(id).join(RECORD)).ok()?;
    serde_json::from_slice::<Record>(&b)
        .ok()
        .filter(|r| r.id == id)
}

/// Bytes used by the files directly in `dir` and one level below.
pub fn dir_size(dir: &Path) -> u64 {
    fn walk(d: &Path, depth: u32) -> u64 {
        let Ok(rd) = fs::read_dir(d) else { return 0 };
        rd.flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() && depth > 0 => walk(&e.path(), depth - 1),
                Ok(m) if m.is_file() => m.len(),
                _ => 0,
            })
            .sum()
    }
    walk(dir, 2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Download,
    Unpack,
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    /// Before anything was fetched: the volume is too full.
    NoSpace {
        need: u64,
        have: u64,
    },
    Download(DownloadError),
    Unpack(String),
    /// The unpacked dictionary did not open or did not answer the sample lookup.
    Check(String),
    Io(String),
    Cancelled,
}

impl InstallError {
    pub fn message(&self) -> String {
        match self {
            InstallError::NoSpace { need, have } => {
                format!("Not enough free space: this needs {}, {} is free. Remove books or other dictionaries first.", fmt_size(*need), fmt_size(*have))
            }
            InstallError::Download(e) => e.message(),
            InstallError::Unpack(m) => m.clone(),
            InstallError::Check(m) => {
                format!("The downloaded dictionary does not work ({m}). Nothing was installed.")
            }
            InstallError::Io(m) => format!("Could not write the dictionary: {m}"),
            InstallError::Cancelled => {
                "Cancelled. The part already downloaded is kept for next time.".into()
            }
        }
    }
}

impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        if e.raw_os_error() == Some(libc::ENOSPC) {
            return InstallError::Io("the storage is full".into());
        }
        InstallError::Io(e.to_string())
    }
}

fn unpack_err(e: UnpackError) -> InstallError {
    match e {
        UnpackError::Cancelled => InstallError::Cancelled,
        e => InstallError::Unpack(e.message()),
    }
}

/// "1.4 MB", "12 KB", "300 B" (decimal units, as storage is sold).
pub fn fmt_size(n: u64) -> String {
    let f = n as f64;
    if n < 1000 {
        format!("{n} B")
    } else if f < 1e6 {
        format!("{:.0} KB", f / 1e3)
    } else if f < 1e9 {
        if f < 1e7 {
            format!("{:.1} MB", f / 1e6)
        } else {
            format!("{:.0} MB", f / 1e6)
        }
    } else {
        format!("{:.2} GB", f / 1e9)
    }
}

/// Bytes free on the volume of the dictionaries folder.
pub fn free(paths: &Paths, free: &dyn Fn(&Path) -> io::Result<u64>) -> Option<u64> {
    free(existing_ancestor(&paths.dicts)?).ok()
}

/// Bytes an install of `e` needs right now: what is left to download, the installed size,
/// and a margin. An already complete download counts as downloaded.
pub fn space_needed(paths: &Paths, e: &Entry) -> u64 {
    let dest = paths.downloads().join(e.file_name());
    let have = if fs::metadata(&dest)
        .map(|m| m.len() == e.size)
        .unwrap_or(false)
    {
        e.size
    } else {
        fs::metadata(part_of(&dest))
            .map(|m| m.len().min(e.size))
            .unwrap_or(0)
    };
    (e.size - have) + e.installed_size + SPACE_MARGIN
}

fn part_of(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

/// Downloads, verifies, unpacks, checks and installs `e`, replacing an installed version.
/// `progress(phase, done, total)`. On any error nothing changes in the dictionaries folder;
/// a partial download is kept for resuming unless it failed verification.
pub fn install(
    t: &dyn Transport,
    paths: &Paths,
    e: &Entry,
    free_fn: &dyn Fn(&Path) -> io::Result<u64>,
    progress: &mut dyn FnMut(Phase, u64, u64),
    cancel: &AtomicBool,
) -> Result<Record, InstallError> {
    fs::create_dir_all(&paths.dicts)?;
    fs::create_dir_all(paths.downloads())?;
    let need = space_needed(paths, e);
    if let Some(have) = free(paths, free_fn) {
        if have < need {
            return Err(InstallError::NoSpace { need, have });
        }
    }
    let dest = paths.downloads().join(e.file_name());
    progress(Phase::Download, 0, e.size);
    let size = e.size;
    download::fetch_verified(
        t,
        &e.urls,
        e.size,
        &e.sha256,
        &dest,
        e.installed_size,
        free_fn,
        &mut |d| progress(Phase::Download, d, size),
        cancel,
    )
    .map_err(|err| match err {
        DownloadError::Cancelled => InstallError::Cancelled,
        DownloadError::NoSpace { need, have } => InstallError::NoSpace { need, have },
        other => InstallError::Download(other),
    })?;
    if cancel.load(Ordering::Relaxed) {
        return Err(InstallError::Cancelled);
    }

    let same = paths.same_volume();
    let staging = if same {
        paths.staging_root().join(&e.id)
    } else {
        paths.dicts.join(format!(".{}.tmp", e.id))
    };
    remove_tree(&staging);
    fs::create_dir_all(&staging)?;
    let result = build(e, &dest, &staging, progress, cancel).and_then(|rec| {
        swap_in(paths, &e.id, &staging, same)?;
        Ok(rec)
    });
    match &result {
        Ok(_) => {
            let _ = fs::remove_file(&dest);
        }
        Err(InstallError::Check(_)) => {
            // A file that passed its checksum but does not work will not get better: drop it.
            let _ = fs::remove_file(&dest);
            remove_tree(&staging);
        }
        Err(_) => remove_tree(&staging),
    }
    result
}

/// Unpack into `staging`, check, and write the licence notes and record.
fn build(
    e: &Entry,
    archive: &Path,
    staging: &Path,
    progress: &mut dyn FnMut(Phase, u64, u64),
    cancel: &AtomicBool,
) -> Result<Record, InstallError> {
    let size = e.size;
    progress(Phase::Unpack, 0, size);
    let limits = unpack_limits(e);
    let un = unpack::unpack(
        e.format,
        archive,
        staging,
        &e.id,
        Some(&e.name),
        &limits,
        &mut |d| progress(Phase::Unpack, d.min(size), size),
        cancel,
    )
    .map_err(unpack_err)?;
    progress(Phase::Check, 0, 1);
    let dict =
        rosie_dict::Dictionary::open(&un.ifo).map_err(|x| InstallError::Check(x.to_string()))?;
    if dict.word_count() == 0 {
        return Err(InstallError::Check("it has no entries".into()));
    }
    if !e.sample.is_empty() {
        match dict.lookup(&e.sample) {
            Ok(v) if !v.is_empty() => {}
            Ok(_) => {
                return Err(InstallError::Check(format!(
                    "\u{201c}{}\u{201d} is missing",
                    e.sample
                )))
            }
            Err(x) => return Err(InstallError::Check(x.to_string())),
        }
    }
    let words = dict.word_count() as u64;
    drop(dict);
    let docs: Vec<String> = un
        .docs
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    let mut rec = Record {
        id: e.id.clone(),
        name: e.name.clone(),
        from: e.from.clone(),
        to: e.to.clone(),
        source: e.source.clone(),
        edition: e.edition.clone(),
        licence: e.licence.clone(),
        licence_url: e.licence_url.clone(),
        attribution: e.attribution.clone(),
        homepage: e.homepage.clone(),
        url: e.urls[0].clone(),
        sha256: e.sha256.clone(),
        words,
        bytes: 0,
        ifo: un
            .ifo
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        sample: e.sample.clone(),
        docs,
    };
    fs::write(staging.join(ABOUT), about_text(&rec))?;
    rec.bytes = dir_size(staging);
    fs::write(
        staging.join(RECORD),
        serde_json::to_vec_pretty(&rec).map_err(|x| InstallError::Io(x.to_string()))?,
    )?;
    progress(Phase::Check, 1, 1);
    Ok(rec)
}

/// Generous bounds on what an archive may declare: a bomb is stopped, real dictionaries
/// (whose plain `.dict` is often 4-6 times the installed, compressed size) pass.
pub fn unpack_limits(e: &Entry) -> crate::archive::Limits {
    let cap = e.installed_size.saturating_mul(16).max(256 << 20);
    crate::archive::Limits {
        max_entries: 2000,
        max_total: cap,
        max_file: cap,
    }
}

/// The human-readable note written beside the dictionary.
pub fn about_text(r: &Record) -> String {
    let langs = if r.from == r.to {
        crate::lang::name(&r.from).to_string()
    } else {
        format!(
            "{} to {}",
            crate::lang::name(&r.from),
            crate::lang::name(&r.to)
        )
    };
    let mut s = format!(
        "{}\n{langs}, {} headwords\n\nSource: {}, edition {}\nDownloaded from: {}\nSHA-256: {}\n\nLicence: {} ({})\n{}\n",
        r.name, r.words, r.source, r.edition, r.url, r.sha256, r.licence, r.licence_url, r.attribution
    );
    if !r.homepage.is_empty() {
        s.push_str(&format!("Homepage: {}\n", r.homepage));
    }
    if !r.docs.is_empty() {
        s.push_str(&format!(
            "\nThe licence and notes that came with the dictionary are in this folder: {}.\n",
            r.docs.join(", ")
        ));
    }
    s.push_str(
        "\nInstalled by the Dictionaries app of eros. Remove it there, or delete this folder.\n",
    );
    s
}

/// Renames `staging` to `<dicts>/<id>`, moving an existing version out of the way first and
/// deleting it last; on failure the old version is put back.
fn swap_in(paths: &Paths, id: &str, staging: &Path, same: bool) -> Result<(), InstallError> {
    let target = paths.dir(id);
    let old = if target.exists() {
        let old = trash_slot(paths, id, same);
        fs::rename(&target, &old)?;
        Some(old)
    } else {
        None
    };
    if let Err(err) = fs::rename(staging, &target) {
        if let Some(old) = &old {
            let _ = fs::rename(old, &target);
        }
        return Err(err.into());
    }
    if let Some(old) = old {
        remove_tree(&old);
    }
    Ok(())
}

fn trash_slot(paths: &Paths, id: &str, same: bool) -> PathBuf {
    let base = if same {
        paths.trash_root()
    } else {
        paths.dicts.clone()
    };
    let _ = fs::create_dir_all(&base);
    for n in 0.. {
        let p = if same {
            base.join(format!("{id}-{n}"))
        } else {
            base.join(format!(".{id}.old{n}"))
        };
        if !p.exists() {
            return p;
        }
    }
    unreachable!()
}

fn remove_tree(p: &Path) {
    if p.is_dir() {
        let _ = fs::remove_dir_all(p);
    } else if p.exists() {
        let _ = fs::remove_file(p);
    }
}

/// Removes an installed dictionary. The folder is first renamed away, so the reader never
/// sees half of it, then deleted. Only folders this app installed (with a record), or any
/// folder directly in the dictionaries folder when `any` is set.
pub fn remove(paths: &Paths, id: &str, any: bool) -> Result<(), InstallError> {
    if id.is_empty() || id.starts_with('.') || id.contains('/') || id.contains("..") {
        return Err(InstallError::Io("bad name".into()));
    }
    let dir = paths.dir(id);
    if !dir.is_dir() {
        return Ok(());
    }
    if !any && record(paths, id).is_none() {
        return Err(InstallError::Io("not installed by this app".into()));
    }
    let same = paths.same_volume();
    let slot = trash_slot(paths, id, same);
    fs::rename(&dir, &slot)?;
    remove_tree(&slot);
    Ok(())
}

/// Clears leftovers of interrupted runs: staging and trash folders, dot folders in the
/// dictionaries folder, and downloads that belong to no current catalogue entry (a partial
/// or complete download of a current entry is kept for resuming).
pub fn cleanup(paths: &Paths, cat: &Catalogue) {
    remove_tree(&paths.staging_root());
    remove_tree(&paths.trash_root());
    if let Ok(rd) = fs::read_dir(&paths.dicts) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('.')
                && (n.ends_with(".tmp") || n.contains(".old"))
                && e.path().is_dir()
            {
                remove_tree(&e.path());
            }
        }
    }
    let keep: std::collections::HashSet<String> = cat
        .dictionaries
        .iter()
        .flat_map(|d| [d.file_name(), format!("{}.part", d.file_name())])
        .collect();
    if let Ok(rd) = fs::read_dir(paths.downloads()) {
        for e in rd.flatten() {
            if !keep.contains(&*e.file_name().to_string_lossy()) {
                remove_tree(&e.path());
            }
        }
    }
}

/// Whether the catalogue has a different edition of an installed dictionary.
pub fn update_available(rec: &Record, cat: &Catalogue) -> bool {
    cat.get(&rec.id)
        .is_some_and(|e| e.edition != rec.edition || e.sha256 != rec.sha256)
}

#[cfg(test)]
mod tests;
