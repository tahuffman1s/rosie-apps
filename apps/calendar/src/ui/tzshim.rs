//! Keeps the CalDAV service's time zone in step with the app's.
//!
//! - `set_tz`: the service gets its own `Tz` for the device zone (a `Tz` is not `Clone`);
//!   with it, `create_event` / `update_event` add the VTIMEZONEs the event refers to and set
//!   DTSTAMP / LAST-MODIFIED. Called when the app opens and whenever the device zone changes.
//! - `register_timezones`: registers the VTIMEZONEs of cached remote events with the app's
//!   `Tz`, so non-IANA TZIDs (Outlook's "W. Europe Standard Time", ...) resolve. Called after
//!   the warm-up and after each SyncDone / Changed.

use crate::caldav::CalDav;
use crate::tz::Tz;
use std::sync::Arc;

/// Give the service a copy of the device zone.
pub fn set_tz(svc: &CalDav, tz: &Tz) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let copy = tz
        .device_name()
        .and_then(Tz::iana)
        .unwrap_or_else(|| Tz::fixed(tz.device_offset(now)));
    svc.set_tz(Arc::new(copy));
}

/// Register the VTIMEZONEs of remote events with `tz`.
pub fn register_timezones(svc: &CalDav, tz: &Tz) {
    svc.register_timezones(tz);
}
