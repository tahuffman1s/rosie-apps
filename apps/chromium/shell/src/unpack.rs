//! The engine comes packed: Rosie's store takes no package that unpacks to more than
//! 64 MiB, and the engine is larger. `payload.tar.zst` in the app's folder is unpacked at
//! the first start and then removed. As long as it is there the next start unpacks again,
//! so an unpacking that was cut short starts over.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const PAYLOAD: &str = "payload.tar.zst";
pub const ENGINE: &str = "engine";

/// How far, per mille.
#[derive(Clone, Default)]
pub struct Done(Arc<AtomicU32>);

impl Done {
    pub fn per_mille(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }
}

struct Counted<R> {
    from: R,
    read: u64,
    all: u64,
    done: Done,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(buf)?;
        self.read += n as u64;
        self.done.0.store(
            (self.read * 1000 / self.all.max(1)).min(1000) as u32,
            Ordering::Relaxed,
        );
        Ok(n)
    }
}

pub fn needed(app: &Path) -> bool {
    app.join(PAYLOAD).is_file()
}

/// Unpack `payload.tar.zst` in `app` to `app/engine`; returns that folder.
pub fn unpack(app: &Path, done: &Done) -> io::Result<PathBuf> {
    let packed = app.join(PAYLOAD);
    let (new, engine) = (app.join(".engine.tmp"), app.join(ENGINE));
    for old in [&new, &engine] {
        match fs::remove_dir_all(old) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    fs::create_dir_all(&new)?;
    let file = File::open(&packed)?;
    let all = file.metadata()?.len();
    let counted = Counted {
        from: BufReader::with_capacity(1 << 17, file),
        read: 0,
        all,
        done: done.clone(),
    };
    let plain = ruzstd::decoding::StreamingDecoder::new(counted).map_err(io::Error::other)?;
    let mut tar = tar::Archive::new(plain);
    // The volume is FAT: it keeps neither modes nor owners, and has no links.
    tar.set_preserve_permissions(false);
    tar.set_preserve_mtime(false);
    for entry in tar.entries()? {
        let mut entry = entry?;
        // `unpack_in` refuses paths that lead out of the folder.
        if !entry.unpack_in(&new)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a path in the payload leads out of it",
            ));
        }
    }
    fs::rename(&new, &engine)?;
    // On the eMMC before the payload is gone.
    for f in fs::read_dir(&engine)?.flatten() {
        if f.path().is_file() {
            File::open(f.path())?.sync_all()?;
        }
    }
    fs::remove_file(&packed)?;
    Ok(engine)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn payload(app: &Path) {
        let t = app.join("tree");
        fs::create_dir_all(t.join("fonts")).unwrap();
        fs::write(t.join("headless_shell"), vec![7u8; 300_000]).unwrap();
        fs::write(t.join("fonts/a.ttf"), b"font").unwrap();
        let ok = Command::new("sh")
            .current_dir(&t)
            .arg("-c")
            .arg("tar -cf - . | zstd -q -19 --long=27 -o ../payload.tar.zst")
            .status()
            .unwrap()
            .success();
        assert!(ok, "needs tar and zstd");
        fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn unpacks_once_and_starts_over_when_cut_short() {
        let d = tempfile::tempdir().unwrap();
        payload(d.path());
        // An earlier try that was cut short, and an older engine.
        fs::create_dir_all(d.path().join(".engine.tmp/fonts")).unwrap();
        fs::create_dir_all(d.path().join("engine")).unwrap();
        fs::write(d.path().join("engine/stale"), b"x").unwrap();
        assert!(needed(d.path()));
        let done = Done::default();
        let e = unpack(d.path(), &done).unwrap();
        assert_eq!(fs::read(e.join("headless_shell")).unwrap().len(), 300_000);
        assert_eq!(fs::read(e.join("fonts/a.ttf")).unwrap(), b"font");
        assert!(!e.join("stale").exists());
        assert!(!needed(d.path()));
        assert_eq!(done.per_mille(), 1000);
    }

    #[test]
    fn a_damaged_payload_is_an_error_and_stays() {
        let d = tempfile::tempdir().unwrap();
        payload(d.path());
        let p = d.path().join(PAYLOAD);
        let b = fs::read(&p).unwrap();
        fs::write(&p, &b[..b.len() / 2]).unwrap();
        assert!(unpack(d.path(), &Done::default()).is_err());
        assert!(needed(d.path()));
        assert!(!d.path().join("engine").exists());
    }
}
