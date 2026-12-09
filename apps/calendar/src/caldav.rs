//! CalDAV sync: documented stub. No networking is implemented yet.
//!
//! Intended design: the local `Store` stays the source of truth on the device.
//! A `CalDavClient` lists the remote collection (href + ETag), fetches changed
//! `.ics` bodies, and PUTs/DELETEs local changes with `If-Match`. A sync pass:
//!
//! 1. `list` the remote; compare ETags against `SyncState` (saved next to the store).
//! 2. For each new/changed remote href, `get` it and write `<uid>.ics` atomically.
//! 3. For each local file changed since the last pass, `put` it (ETag from state);
//!    on a 412 conflict prefer the server copy and keep the local one as
//!    `<uid>.conflict.ics`.
//! 4. Remote deletions remove local files; local deletions `delete` remotely.
//!
//! Transport (HTTP over TLS) is left to the UI/SDK layer, which implements the trait.

use crate::error::{Error, Result};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteEntry {
    pub href: String,
    pub etag: String,
}

pub trait CalDavClient {
    /// Entries of the remote calendar collection.
    fn list(&mut self) -> Result<Vec<RemoteEntry>>;
    /// Fetch one resource body (an iCalendar document) and its ETag.
    fn get(&mut self, href: &str) -> Result<(String, String)>;
    /// Create/update a resource; returns the new ETag. `if_match` is the last known ETag.
    fn put(&mut self, href: &str, ics: &str, if_match: Option<&str>) -> Result<String>;
    fn delete(&mut self, href: &str, if_match: Option<&str>) -> Result<()>;
}

/// ETags known from the previous pass, keyed by UID.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncState {
    pub etags: BTreeMap<String, String>,
}

/// Client that fails every call; the default until sync is implemented.
pub struct NoSync;

impl CalDavClient for NoSync {
    fn list(&mut self) -> Result<Vec<RemoteEntry>> {
        Err(Error::Unsupported("CalDAV sync"))
    }
    fn get(&mut self, _: &str) -> Result<(String, String)> {
        Err(Error::Unsupported("CalDAV sync"))
    }
    fn put(&mut self, _: &str, _: &str, _: Option<&str>) -> Result<String> {
        Err(Error::Unsupported("CalDAV sync"))
    }
    fn delete(&mut self, _: &str, _: Option<&str>) -> Result<()> {
        Err(Error::Unsupported("CalDAV sync"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nosync_is_unsupported() {
        let mut c = NoSync;
        assert!(matches!(c.list(), Err(Error::Unsupported(_))));
        assert!(matches!(c.delete("x", None), Err(Error::Unsupported(_))));
    }
}
