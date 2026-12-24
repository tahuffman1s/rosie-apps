//! What the app keeps: its settings and the articles read lately in its data folder, and the
//! ZIM files themselves in the `wiki` folder beside the books, where they can also be put by
//! hand over USB.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::zim::Zim;

/// The folder under the books root that holds the ZIM files.
pub const SUBDIR: &str = "wiki";
/// Articles remembered.
pub const MAX_HISTORY: usize = 60;
/// The storage of the reader is FAT32: no file can be larger than this.
pub const MAX_FILE: u64 = u32::MAX as u64;

/// Write `bytes` to `path` atomically: a `.tmp` sibling, synced, then renamed over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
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

fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, v: &T) {
    if let Err(e) = serde_json::to_vec_pretty(v)
        .map_err(io::Error::other)
        .and_then(|b| write_atomic(path, &b))
    {
        eprintln!("wiki: {}: {e}", path.display());
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
    Huge,
}

impl TextSize {
    pub const ALL: [TextSize; 4] = [
        TextSize::Small,
        TextSize::Medium,
        TextSize::Large,
        TextSize::Huge,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TextSize::Small => "Small",
            TextSize::Medium => "Medium",
            TextSize::Large => "Large",
            TextSize::Huge => "Huge",
        }
    }
}

fn yes() -> bool {
    true
}

fn english() -> String {
    "eng".into()
}

fn wikipedia() -> String {
    "wikipedia".into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub size: TextSize,
    #[serde(default = "yes")]
    pub serif: bool,
    /// The language (ISO 639-3) and the project the list of downloads is shown for.
    #[serde(default = "english")]
    pub lang: String,
    #[serde(default = "wikipedia")]
    pub project: String,
    /// The file last read (its name in the folder), opened again at the next start.
    #[serde(default)]
    pub last: String,
    /// The folder downloads are saved to; empty for the `wiki` folder of the reader's books.
    #[serde(default)]
    pub folder: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            size: TextSize::Medium,
            serif: true,
            lang: english(),
            project: wikipedia(),
            last: String::new(),
            folder: String::new(),
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Settings {
        std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        write_json(&dir.join("settings.json"), self);
    }
}

/// An article that was read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visit {
    /// The ZIM file, by name.
    pub file: String,
    /// The article's content path in it.
    pub path: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// Newest first.
    pub visits: Vec<Visit>,
}

impl History {
    pub fn load(dir: &Path) -> History {
        read_json(&dir.join("history.json"))
    }

    pub fn save(&self, dir: &Path) {
        write_json(&dir.join("history.json"), self);
    }

    /// Put a visit on top (an earlier visit of the same article goes).
    pub fn add(&mut self, v: Visit) {
        self.visits
            .retain(|o| !(o.file == v.file && o.path == v.path));
        self.visits.insert(0, v);
        self.visits.truncate(MAX_HISTORY);
    }

    /// Forget the articles of a file that was deleted.
    pub fn forget(&mut self, file: &str) {
        self.visits.retain(|v| v.file != file);
    }
}

/// A ZIM file in the folder and what it says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    pub path: PathBuf,
    /// The file name.
    pub name: String,
    pub size: u64,
    pub title: String,
    pub description: String,
    /// "2024-06-18"
    pub date: String,
    pub articles: Option<u64>,
    /// Why the file cannot be read, when it cannot.
    pub broken: Option<String>,
}

impl Book {
    /// "3 821 articles · June 2024 · 8.6 MB"
    pub fn facts(&self) -> String {
        let mut parts = Vec::new();
        if let Some(n) = self.articles {
            parts.push(format!("{} articles", thousands(n)));
        }
        if let Some(d) = month_year(&self.date) {
            parts.push(d);
        }
        parts.push(size_text(self.size));
        parts.join("  \u{b7}  ")
    }
}

/// The ZIM files in `dir`, by title. Files still being downloaded (`.part`) are not listed.
pub fn library(dir: &Path) -> Vec<Book> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.to_ascii_lowercase().ends_with(".zim") || name.starts_with('.') || !path.is_file()
        {
            continue;
        }
        let size = e.metadata().map_or(0, |m| m.len());
        let mut b = Book {
            path: path.clone(),
            title: name.trim_end_matches(".zim").replace('_', " "),
            name,
            size,
            ..Default::default()
        };
        match Zim::open(&path) {
            Ok(z) => {
                if let Some(t) = z.metadata("Title") {
                    b.title = t;
                }
                b.description = z.metadata("Description").unwrap_or_default();
                b.date = z.metadata("Date").unwrap_or_default();
                b.articles = z.article_count();
                if let Some(f) = z
                    .metadata("Flavour")
                    .map(|f| flavour(&f))
                    .filter(|f| !f.is_empty())
                {
                    b.description = if b.description.is_empty() {
                        f.to_string()
                    } else {
                        format!("{} ({})", b.description, f.to_lowercase())
                    };
                }
            }
            Err(e) => b.broken = Some(e.to_string()),
        }
        out.push(b);
    }
    out.sort_by(|a, b| (a.title.to_lowercase(), &a.name).cmp(&(b.title.to_lowercase(), &b.name)));
    out
}

/// Whether a volume holds files of 4 GB and more: told from its first sector, which names the
/// file system whatever driver mounted it (some kernels mount exFAT cards under another
/// name); when that cannot be read, from the name it is mounted under.
pub fn large_files(device: &Path, fstype: &str) -> bool {
    let mut sector = [0u8; 512];
    let read = std::fs::File::open(device)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut sector));
    match read {
        Ok(()) => sector_large_files(&sector).unwrap_or(fstype != "vfat" && fstype != "msdos"),
        Err(_) => !matches!(fstype, "vfat" | "msdos" | ""),
    }
}

/// What the first sector of a volume says: exFAT and NTFS hold large files, FAT does not.
/// None when it names none of them.
pub fn sector_large_files(sector: &[u8]) -> Option<bool> {
    let at = |from: usize, name: &[u8]| sector.get(from..from + name.len()) == Some(name);
    if at(3, b"EXFAT   ") || at(3, b"NTFS    ") {
        Some(true)
    } else if at(82, b"FAT32   ")
        || at(54, b"FAT16   ")
        || at(54, b"FAT12   ")
        || at(54, b"FAT     ")
    {
        Some(false)
    } else {
        None
    }
}

/// The ZIM files of several folders as one list, by title (a folder named twice counts once).
pub fn libraries(dirs: &[PathBuf]) -> Vec<Book> {
    let mut seen: Vec<&PathBuf> = Vec::new();
    let mut out = Vec::new();
    for d in dirs {
        if !seen.contains(&d) {
            seen.push(d);
            out.extend(library(d));
        }
    }
    out.sort_by(|a, b| (a.title.to_lowercase(), &a.name).cmp(&(b.title.to_lowercase(), &b.name)));
    out
}

/// The folders inside `dir` to pick from, by name. Hidden and system folders are left out.
pub fn subfolders(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            !n.starts_with('.')
                && !n.eq_ignore_ascii_case("system")
                && !n.eq_ignore_ascii_case("System Volume Information")
                && !n.eq_ignore_ascii_case("LOST.DIR")
        })
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// What a "flavour" of a Kiwix file means, in words.
pub fn flavour(f: &str) -> &'static str {
    match f.trim().trim_start_matches('_') {
        "mini" => "Introductions only",
        "nopic" => "Without pictures",
        "maxi" => "With pictures",
        _ => "",
    }
}

/// "1.4 GB", "312 MB", "12 KB".
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 10 << 20 {
        format!("{:.0} MB", bytes as f64 / (1u64 << 20) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// "6 841 233"
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

/// "2024-06-18" as "June 2024".
pub fn month_year(date: &str) -> Option<String> {
    const M: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut p = date.split(['-', 'T']);
    let (y, m) = (
        p.next()?.parse::<u32>().ok()?,
        p.next()?.parse::<usize>().ok()?,
    );
    let month = M.get(m.checked_sub(1)?)?;
    (1990..2200).contains(&y).then(|| format!("{month} {y}"))
}

/// Bytes free on the file system holding `path` (or its nearest existing ancestor).
pub fn free_space(path: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let mut p: PathBuf = path.to_path_buf();
    while !p.exists() {
        match p.parent() {
            Some(q) if !q.as_os_str().is_empty() => p = q.to_path_buf(),
            _ => {
                p = PathBuf::from(".");
                break;
            }
        }
    }
    let c = std::ffi::CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated string and `st` a valid out-pointer.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_sector_tells_the_file_system() {
        let mut s = [0u8; 512];
        assert_eq!(sector_large_files(&s), None);
        s[3..11].copy_from_slice(b"EXFAT   ");
        assert_eq!(sector_large_files(&s), Some(true));
        let mut s = [0u8; 512];
        s[3..11].copy_from_slice(b"MSDOS5.0");
        s[82..90].copy_from_slice(b"FAT32   ");
        assert_eq!(sector_large_files(&s), Some(false));
        assert_eq!(sector_large_files(&s[..40]), None);
        // A device that cannot be read: the name of the mount decides.
        let none = Path::new("/nonexistent/device");
        assert!(
            large_files(none, "exfat") && large_files(none, "sdfat") && !large_files(none, "vfat")
        );
    }

    #[test]
    fn texts() {
        assert_eq!(size_text(900), "1 KB");
        assert_eq!(size_text(5 << 20), "5.0 MB");
        assert_eq!(size_text(312 << 20), "312 MB");
        assert_eq!(size_text(3 << 30), "3.0 GB");
        assert_eq!(thousands(6841233), "6\u{202f}841\u{202f}233");
        assert_eq!(thousands(12), "12");
        assert_eq!(month_year("2024-06-18").as_deref(), Some("June 2024"));
        assert_eq!(
            month_year("2024-06-18T00:00:00Z").as_deref(),
            Some("June 2024")
        );
        assert_eq!(month_year("soon"), None);
        assert_eq!(flavour("mini"), "Introductions only");
        assert_eq!(flavour("_nopic"), "Without pictures");
        assert_eq!(flavour(""), "");
    }

    #[test]
    fn settings_and_history_survive() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(d.path()), Settings::default());
        let s = Settings {
            size: TextSize::Large,
            serif: false,
            lang: "deu".into(),
            ..Default::default()
        };
        s.save(d.path());
        assert_eq!(Settings::load(d.path()), s);
        let mut h = History::default();
        for i in 0..MAX_HISTORY + 5 {
            h.add(Visit {
                file: "a.zim".into(),
                path: format!("P{i}"),
                title: format!("P {i}"),
            });
        }
        h.add(Visit {
            file: "a.zim".into(),
            path: "P3".into(),
            title: "again".into(),
        });
        assert_eq!(h.visits.len(), MAX_HISTORY);
        assert_eq!(h.visits[0].title, "again");
        h.save(d.path());
        assert_eq!(History::load(d.path()), h);
        h.forget("a.zim");
        assert!(h.visits.is_empty());
    }

    #[test]
    fn the_library_lists_zim_files_with_their_own_titles() {
        let d = tempfile::tempdir().unwrap();
        let mut w = crate::zimw::Writer::new();
        w.article("Tea", "Tea", "<p>Tea.</p>")
            .meta("Title", "Tea Wiki")
            .meta("Date", "2025-03-01")
            .meta("Counter", "text/html=1")
            .meta("Flavour", "nopic")
            .meta("Description", "All about tea");
        w.write(&d.path().join("tea_2025-03.zim")).unwrap();
        std::fs::write(d.path().join("broken.zim"), b"not a zim file at all").unwrap();
        std::fs::write(d.path().join("other.zim.part"), b"half").unwrap();
        std::fs::write(d.path().join("notes.txt"), b"x").unwrap();
        let lib = library(d.path());
        assert_eq!(lib.len(), 2);
        assert_eq!(
            (lib[0].title.as_str(), lib[0].broken.is_some()),
            ("broken", true)
        );
        assert_eq!(lib[1].title, "Tea Wiki");
        assert_eq!(lib[1].description, "All about tea (without pictures)");
        assert!(
            lib[1].facts().starts_with("1 articles  \u{b7}  March 2025"),
            "{}",
            lib[1].facts()
        );
        assert!(free_space(d.path()).unwrap() > 0);
    }
}
