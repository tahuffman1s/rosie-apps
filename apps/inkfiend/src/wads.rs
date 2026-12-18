//! The game files: WADs found on the reader, and Freedoom fetched on request.
//!
//! The app comes with no game data. A WAD is either a whole game (an IWAD: its maps,
//! pictures and sounds) or an add-on (a PWAD) played on top of one. The player copies
//! their own into the books folder; [`find`] looks for them there (up to five folders
//! deep) and in the app's own `wads/` folder. Freedoom (freedoom.github.io, BSD licence) is
//! a complete free game for the engine, with its own maps and art; "Get Freedoom" fetches
//! its release from GitHub, checked against a pinned SHA-256.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wad {
    pub path: PathBuf,
    /// A whole game (IWAD) rather than an add-on (PWAD).
    pub iwad: bool,
    /// What is shown: the file's name, in capitals.
    pub name: String,
}

/// The kind of a WAD from its first four bytes.
pub fn kind(path: &Path) -> Option<bool> {
    let mut head = [0u8; 4];
    fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    match &head {
        b"IWAD" => Some(true),
        b"PWAD" => Some(false),
        _ => None,
    }
}

/// Every WAD under `roots`, whole games first, then by name.
pub fn find(roots: &[PathBuf]) -> Vec<Wad> {
    let mut out: Vec<Wad> = Vec::new();
    for root in roots {
        walk(root, 0, &mut out);
    }
    out.sort_by(|a, b| {
        b.iwad
            .cmp(&a.iwad)
            .then(a.name.cmp(&b.name))
            .then(a.path.cmp(&b.path))
    });
    out.dedup_by(|a, b| a.path == b.path);
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Wad>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < 5 {
                walk(&path, depth + 1, out);
            }
        } else if name.to_ascii_lowercase().ends_with(".wad") {
            if let Some(iwad) = kind(&path) {
                let stem = name[..name.len() - 4].to_ascii_uppercase();
                out.push(Wad {
                    path,
                    iwad,
                    name: stem,
                });
            }
        }
    }
}

/// The Freedoom release fetched by "Get Freedoom".
pub const FREEDOOM_URL: &str =
    "https://github.com/freedoom/freedoom/releases/download/v0.13.0/freedoom-0.13.0.zip";
pub const FREEDOOM_SHA256: &str =
    "3f9b264f3e3ce503b4fb7f6bdcb1f419d93c7b546f4df3e874dd878db9688f59";
pub const FREEDOOM_BYTES: u64 = 24_143_781;
/// What is kept of it.
const FREEDOOM_KEEP: [&str; 4] = [
    "freedoom1.wad",
    "freedoom2.wad",
    "COPYING.txt",
    "CREDITS.txt",
];

/// Fetch Freedoom into `dir` (`<app data>/wads`). `progress` hears the bytes so far.
pub fn get_freedoom(dir: &Path, mut progress: impl FnMut(u64)) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let zip_path = dir.join(".freedoom.zip.part");
    let resp = ureq::get(FREEDOOM_URL)
        .timeout(std::time::Duration::from_secs(60))
        .call()
        .map_err(|e| format!("Could not fetch Freedoom: {e}"))?;
    let mut r = resp.into_reader();
    let mut f = fs::File::create(&zip_path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        let n = r
            .read(&mut buf)
            .map_err(|e| format!("The download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        progress(got);
    }
    drop(f);
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != FREEDOOM_SHA256 {
        let _ = fs::remove_file(&zip_path);
        return Err("The download was not the expected file.".into());
    }
    let data = fs::read(&zip_path).map_err(|e| e.to_string())?;
    let res = unzip(&data, dir, &FREEDOOM_KEEP);
    let _ = fs::remove_file(&zip_path);
    res
}

/// Take the files named `keep` (by their name without folders) out of a zip archive into
/// `dir`. Stored and deflated entries only, which is what release archives hold.
pub fn unzip(data: &[u8], dir: &Path, keep: &[&str]) -> Result<(), String> {
    let u16_at = |o: usize| -> Option<usize> {
        data.get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let u32_at = |o: usize| -> Option<usize> {
        data.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let bad = || "The archive is damaged.".to_string();
    // The end of central directory record, within the last 64 KiB.
    let from = data.len().saturating_sub(22 + 65_535);
    let eocd = (from..data.len().saturating_sub(21))
        .rev()
        .find(|&o| data[o..o + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(bad)?;
    let count = u16_at(eocd + 10).ok_or_else(bad)?;
    let mut o = u32_at(eocd + 16).ok_or_else(bad)?;
    for _ in 0..count {
        if data.get(o..o + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err(bad());
        }
        let method = u16_at(o + 10).ok_or_else(bad)?;
        let csize = u32_at(o + 20).ok_or_else(bad)?;
        let usize_ = u32_at(o + 24).ok_or_else(bad)?;
        let (nlen, xlen, clen) = (
            u16_at(o + 28).ok_or_else(bad)?,
            u16_at(o + 30).ok_or_else(bad)?,
            u16_at(o + 32).ok_or_else(bad)?,
        );
        let local = u32_at(o + 42).ok_or_else(bad)?;
        let name =
            String::from_utf8_lossy(data.get(o + 46..o + 46 + nlen).ok_or_else(bad)?).into_owned();
        o += 46 + nlen + xlen + clen;
        let base = name.rsplit('/').next().unwrap_or("");
        if !keep.contains(&base) {
            continue;
        }
        let (ln, lx) = (
            u16_at(local + 26).ok_or_else(bad)?,
            u16_at(local + 28).ok_or_else(bad)?,
        );
        let start = local + 30 + ln + lx;
        let raw = data.get(start..start + csize).ok_or_else(bad)?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                let mut v = Vec::with_capacity(usize_);
                flate2::read::DeflateDecoder::new(raw)
                    .read_to_end(&mut v)
                    .map_err(|_| bad())?;
                v
            }
            _ => return Err(bad()),
        };
        if bytes.len() != usize_ {
            return Err(bad());
        }
        let tmp = dir.join(format!(".{base}.part"));
        fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        fs::rename(&tmp, dir.join(base)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wads_are_found_by_their_header_whole_games_first() {
        let t = tempfile::tempdir().unwrap();
        let deep = t.path().join("a/b");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("mine.wad"), b"IWAD\0\0\0\0").unwrap();
        fs::write(t.path().join("addon.WAD"), b"PWAD\0\0\0\0").unwrap();
        fs::write(t.path().join("broken.wad"), b"nope").unwrap();
        fs::write(t.path().join("notes.txt"), b"IWAD").unwrap();
        fs::create_dir_all(t.path().join(".hidden")).unwrap();
        fs::write(t.path().join(".hidden/x.wad"), b"IWAD").unwrap();
        let found = find(&[t.path().to_path_buf()]);
        let names: Vec<(&str, bool)> = found.iter().map(|w| (w.name.as_str(), w.iwad)).collect();
        assert_eq!(names, vec![("MINE", true), ("ADDON", false)]);
    }

    #[test]
    fn a_zip_gives_up_only_the_files_asked_for() {
        // A stored and a deflated entry, made here.
        fn entry(name: &str, body: &[u8], deflate: bool, out: &mut Vec<u8>, central: &mut Vec<u8>) {
            use flate2::write::DeflateEncoder;
            let data = if deflate {
                let mut e = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(body).unwrap();
                e.finish().unwrap()
            } else {
                body.to_vec()
            };
            let off = out.len() as u32;
            let m: u16 = if deflate { 8 } else { 0 };
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0]);
            out.extend_from_slice(&m.to_le_bytes());
            out.extend_from_slice(&[0; 8]);
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&data);
            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0]);
            central.extend_from_slice(&m.to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&off.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let (mut z, mut c) = (Vec::new(), Vec::new());
        entry(
            "pack/freedoom1.wad",
            &b"IWAD".repeat(1000),
            true,
            &mut z,
            &mut c,
        );
        entry("pack/README.html", b"skip me", false, &mut z, &mut c);
        entry("pack/COPYING.txt", b"BSD", false, &mut z, &mut c);
        let cd = z.len() as u32;
        z.extend_from_slice(&c);
        z.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 3, 0, 3, 0]);
        z.extend_from_slice(&(c.len() as u32).to_le_bytes());
        z.extend_from_slice(&cd.to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        let t = tempfile::tempdir().unwrap();
        unzip(&z, t.path(), &FREEDOOM_KEEP).unwrap();
        assert_eq!(
            fs::read(t.path().join("freedoom1.wad")).unwrap(),
            b"IWAD".repeat(1000)
        );
        assert_eq!(fs::read(t.path().join("COPYING.txt")).unwrap(), b"BSD");
        assert!(!t.path().join("README.html").exists());
    }
}
