//! The page as the engine draws it: 8-bit grey in a file in memory (`/dev/shm`), written by
//! `software_output_device_eros.cc` (../overlay). Nothing is encoded and nothing is sent.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

const MAGIC: u32 = 0x534f_5245; // "EROS"
const VERSION: u32 = 1;
const HEAD: usize = 64;

pub struct Screen {
    path: PathBuf,
    file: File,
    room: usize,
    seen: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Screen {
    /// Make the file, for pages of up to `w` x `h` pixels.
    pub fn create(path: &Path, w: u32, h: u32) -> io::Result<Screen> {
        let _ = std::fs::remove_file(path);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)?;
        // A page may come out a few pixels larger than asked for (whole CSS pixels).
        let room = (w as usize + 8) * (h as usize + 8);
        file.set_len((HEAD + room) as u64)?;
        let mut head = [0u8; HEAD];
        head[0..4].copy_from_slice(&MAGIC.to_le_bytes());
        head[4..8].copy_from_slice(&VERSION.to_le_bytes());
        file.write_all_at(&head, 0)?;
        Ok(Screen {
            path: path.into(),
            file,
            room,
            seen: 0,
            width: 0,
            height: 0,
            pixels: Vec::new(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn head(&self) -> io::Result<(u32, u32, u32)> {
        let mut b = [0u8; 20];
        self.file.read_exact_at(&mut b, 0)?;
        let at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        Ok((at(8), at(12), at(16)))
    }

    /// Take over the engine's newest picture. `true` when there was one.
    pub fn look(&mut self) -> bool {
        let Ok((w, h, seq)) = self.head() else {
            return false;
        };
        let n = w as usize * h as usize;
        if seq == self.seen || seq % 2 == 1 || n == 0 || n > self.room {
            return false;
        }
        self.pixels.resize(n, 255);
        if self
            .file
            .read_exact_at(&mut self.pixels, HEAD as u64)
            .is_err()
        {
            return false;
        }
        (self.width, self.height) = (w, h);
        // Drawn over while it was read: shown all the same, and looked at again next time.
        self.seen = match self.head() {
            Ok((_, _, now)) if now == seq => seq,
            _ => seq.wrapping_sub(2),
        };
        true
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The engine's side, for tests.
#[doc(hidden)]
pub fn paint(path: &Path, w: u32, h: u32, seq: u32, pixels: &[u8]) {
    let f = OpenOptions::new().write(true).open(path).unwrap();
    f.write_all_at(pixels, HEAD as u64).unwrap();
    let mut b = Vec::new();
    for v in [w, h, seq] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    f.write_all_at(&b, 8).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_taken_once_and_not_half_done() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s");
        let mut s = Screen::create(&p, 4, 2).unwrap();
        assert!(!s.look());
        paint(&p, 4, 2, 1, &[9; 8]);
        assert!(!s.look(), "still being written");
        paint(&p, 4, 2, 2, &[0, 0, 0, 0, 255, 255, 255, 255]);
        assert!(s.look());
        assert!(!s.look());
        assert_eq!((s.width, s.height), (4, 2));
        paint(&p, 5000, 5000, 4, &[]);
        assert!(!s.look(), "larger than the file");
        drop(s);
        assert!(!p.exists());
    }
}
