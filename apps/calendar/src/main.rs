//! Calendar app entry point. See `ui` for the screens and `README.md` for the controls.
//!
//! Local calendar = the events folder (`ROSIE_CALENDAR_DIR`, default
//! `/mnt/ext1/eros/calendar`); CalDAV accounts live in `$ROSIE_APP_DATA/caldav`.

use rosie_app::AppEnv;
use rosie_calendar::store::Store;
use rosie_calendar::ui::{events_dir, CalApp};

fn main() {
    let env = AppEnv::from_env();
    let dir = events_dir(&env);
    let store = match Store::open(&dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("calendar: cannot open {}: {e}", dir.display());
            std::process::exit(1);
        }
    };
    rosie_app::run(CalApp::new(store, &env))
}
