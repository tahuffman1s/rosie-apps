//! Demo scenes at a fixed time: screenshots in the sim and UI tests.
//!
//! Scenes: day, summer, south, polar, noplace, noclock, month, places.

use rosie_app::AppEnv;

use super::{AlmanacApp, Screen};
use crate::day::unix;

pub const SCENES: [&str; 8] = [
    "day", "summer", "south", "polar", "noplace", "noclock", "month", "places",
];

pub fn scene(env: &AppEnv, name: &str) -> AlmanacApp {
    let mut app = AlmanacApp::from_env(env);
    let place = |app: &mut AlmanacApp, name: &str| app.save.place = Some(name.into());
    place(&mut app, "London");
    let mut now = Some((unix(2026, 12, 21, 14, 10), 0));
    match name {
        "summer" => now = Some((unix(2026, 6, 26, 9, 0), 3600)),
        "south" => {
            place(&mut app, "Sydney");
            now = Some((unix(2026, 12, 18, 4, 0), 11 * 3600));
        }
        "polar" => {
            place(&mut app, "Tromsø");
            now = Some((unix(2026, 12, 21, 11, 0), 3600));
        }
        "noplace" => app.save.place = None,
        "noclock" => now = None,
        "month" => app.screen = Screen::Month,
        "places" => app.screen = Screen::Places,
        _ => {}
    }
    app.fix_now(now);
    app
}
