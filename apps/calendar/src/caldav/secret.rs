//! Password storage: `<base>/secrets/<account-id>.secret`, mode 0600 inside a 0700
//! directory, written through a temp file and an atomic rename.
//!
//! Honest limits: on the device the data partition is FAT (vfat), which has no Unix
//! permissions, so the mode is best-effort and has no effect there. The device has no
//! hardware-backed keystore. The password is therefore stored in clear text, exactly
//! like the Wi-Fi password in `/mnt/ext1/eros/wpa_supplicant.conf`, and is readable
//! by anyone who mounts the device over USB. It is never written to `accounts.json`,
//! logs or URLs.

use super::http::Secret;
use crate::error::{Error, Result};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

fn safe_id(id: &str) -> Result<()> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Error::Invalid("bad account id".into()));
    }
    Ok(())
}

pub fn secrets_dir(base: &Path) -> PathBuf {
    base.join("secrets")
}

pub fn secret_path(base: &Path, id: &str) -> PathBuf {
    secrets_dir(base).join(format!("{id}.secret"))
}

/// Store the password of account `id` (replacing an existing one).
pub fn write_secret(base: &Path, id: &str, pass: &Secret) -> Result<()> {
    safe_id(id)?;
    let dir = secrets_dir(base);
    fs::create_dir_all(&dir)?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    let path = secret_path(base, id);
    let tmp = dir.join(format!(".{id}.tmp{}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(pass.expose().as_bytes())?;
        f.sync_all()?;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        fs::rename(&tmp, &path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(res?)
}

pub fn read_secret(base: &Path, id: &str) -> Result<Secret> {
    safe_id(id)?;
    match fs::read_to_string(secret_path(base, id)) {
        Ok(s) => Ok(Secret::new(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(Error::NotFound(format!("password of {id}")))
        }
        Err(e) => Err(e.into()),
    }
}

pub fn remove_secret(base: &Path, id: &str) -> Result<()> {
    safe_id(id)?;
    match fs::remove_file(secret_path(base, id)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
