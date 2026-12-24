//! Persisted CalDAV accounts: `<base>/accounts.json` (no passwords, see
//! [`super::secret`]) plus the per-calendar configuration.
//!
//! Layout under `<base>` (the UI passes `$ROSIE_APP_DATA/caldav`):
//! ```text
//! accounts.json                         accounts and calendar settings
//! secrets/<account-id>.secret           password (0600, dir 0700)
//! <account-id>/<calendar-hash>/cache.json    resources of one calendar
//! <account-id>/<calendar-hash>/outbox.json   pending local changes
//! ```

use super::http::Secret;
use super::secret;
use super::util::{fnv64, now_unix};
use crate::error::{Error, Result};
use crate::store::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn yes() -> bool {
    true
}

/// One calendar collection of an account, with its user settings and sync marks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarCfg {
    /// Canonical path of the collection (the key; see `util::canon_href`).
    pub href: String,
    /// Absolute URL of the collection.
    pub url: String,
    pub displayname: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default = "yes")]
    pub writable: bool,
    #[serde(default = "yes")]
    pub visible: bool,
    /// Last seen collection tag (mirror of the cache).
    #[serde(default)]
    pub ctag: Option<String>,
    /// Last sync-token (mirror of the cache).
    #[serde(default)]
    pub sync_token: Option<String>,
    /// Unix time of the last successful sync (0 = never).
    #[serde(default)]
    pub last_sync: i64,
    #[serde(default)]
    pub last_error: Option<String>,
}

impl CalendarCfg {
    /// Directory name of this calendar's cache below the account directory.
    pub fn hash(&self) -> String {
        format!("{:016x}", fnv64(self.href.as_bytes()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub server_url: String,
    #[serde(default)]
    pub principal_url: String,
    pub home_url: String,
    pub username: String,
    #[serde(default)]
    pub allow_http: bool,
    #[serde(default)]
    pub calendars: Vec<CalendarCfg>,
    /// Unix time the calendar list was last refreshed from the server.
    #[serde(default)]
    pub last_list: i64,
}

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Fresh account id (`a` + 8 hex digits).
pub fn new_account_id(seed: &str) -> String {
    let n = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let h = fnv64(format!("{seed}/{nanos}/{n}/{}", std::process::id()).as_bytes());
    format!("a{:08x}", h & 0xffff_ffff)
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    accounts: Vec<Account>,
}

/// The account list on disk.
pub struct AccountStore {
    base: PathBuf,
    pub accounts: Vec<Account>,
}

impl AccountStore {
    /// Load `<base>/accounts.json` (missing file = no accounts).
    pub fn load(base: &Path) -> Result<AccountStore> {
        let path = base.join("accounts.json");
        let accounts = match std::fs::read_to_string(&path) {
            Ok(s) => {
                serde_json::from_str::<File>(&s)
                    .map_err(|e| Error::Parse(format!("accounts.json: {e}")))?
                    .accounts
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        Ok(AccountStore {
            base: base.to_path_buf(),
            accounts,
        })
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn save(&self) -> Result<()> {
        std::fs::create_dir_all(&self.base)?;
        let f = File {
            version: 1,
            accounts: self.accounts.clone(),
        };
        let json = serde_json::to_vec_pretty(&f).map_err(|e| Error::Invalid(e.to_string()))?;
        write_atomic(&self.base.join("accounts.json"), &json)
    }

    pub fn get(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    /// Add an account: the password file is written first, then `accounts.json`.
    pub fn add(&mut self, acc: Account, pass: &Secret) -> Result<()> {
        secret::write_secret(&self.base, &acc.id, pass)?;
        self.accounts.push(acc);
        if let Err(e) = self.save() {
            let id = self.accounts.pop().map(|a| a.id).unwrap_or_default();
            let _ = secret::remove_secret(&self.base, &id);
            return Err(e);
        }
        Ok(())
    }

    /// Remove an account, its password and its cached calendars.
    pub fn remove(&mut self, id: &str) -> Result<()> {
        self.accounts.retain(|a| a.id != id);
        self.save()?;
        secret::remove_secret(&self.base, id)?;
        let dir = self.base.join(id);
        if dir.is_dir() {
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(())
    }

    pub fn password(&self, id: &str) -> Result<Secret> {
        secret::read_secret(&self.base, id)
    }

    /// Directory of one calendar's cache.
    pub fn calendar_dir(&self, account: &str, cal: &CalendarCfg) -> PathBuf {
        self.base.join(account).join(cal.hash())
    }
}

/// Merge a fresh calendar list from the server into an account (keeps visibility and
/// sync marks; never drops calendars, their outboxes may hold unsent edits).
pub fn merge_calendars(acc: &mut Account, found: &[super::discovery::RemoteCalendar]) {
    for rc in found {
        match acc.calendars.iter_mut().find(|c| c.href == rc.href) {
            Some(c) => {
                c.url = rc.url.clone();
                c.displayname = rc.displayname.clone();
                c.color = rc.color.clone();
                c.writable = rc.writable;
            }
            None => acc.calendars.push(CalendarCfg {
                href: rc.href.clone(),
                url: rc.url.clone(),
                displayname: rc.displayname.clone(),
                color: rc.color.clone(),
                writable: rc.writable,
                visible: true,
                ctag: None,
                sync_token: None,
                last_sync: 0,
                last_error: None,
            }),
        }
    }
    acc.last_list = now_unix();
}
