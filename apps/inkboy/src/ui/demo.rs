//! Demo scenes: screenshots in the sim, and the starting points of the UI tests.
//!
//! Scenes: empty, library, paused, save, load, restart, settings, help, and play (which goes
//! straight into the practice room; the sim script then presses its buttons).
//!
//! The "games" of the scenes are copies of the practice room under made-up names: there is
//! no game in this repository but that one.

use std::path::Path;

use rosie_app::AppEnv;

use super::{InkApp, Screen};
use crate::core::button;
use crate::play::Session;
use crate::shelf::Game;

/// The practice room as a file, marked as a colour game or not.
pub fn game_file(color: bool) -> Vec<u8> {
    let mut rom = crate::practice::rom();
    rom[0x143] = if color { 0x80 } else { 0x00 };
    rom[0x14D] = rom[0x134..=0x14C]
        .iter()
        .fold(0u8, |s, b| s.wrapping_sub(*b).wrapping_sub(1));
    rom
}

pub const NAMES: [(&str, bool); 6] = [
    ("Lantern Cove (World).gbc", true),
    ("Moss Runner.gb", false),
    ("Tiny Orchard (Rev 1).gbc", true),
    ("Paper Kites.gb", false),
    ("Clockwork Pond.gbc", true),
    ("Nine Bells.gb", false),
];

/// Put the made-up games into the books folder.
pub fn plant_games(books: &Path) {
    let dir = books.join("Games");
    let _ = std::fs::create_dir_all(&dir);
    for (name, color) in NAMES {
        let _ = std::fs::write(dir.join(name), game_file(color));
    }
}

/// Play a game for a while without a screen, so it has a place, a picture and a play time.
fn played(app: &InkApp, key: &str, walk: &[(u8, u32)], seconds: u64, now: i64) {
    let Some(game) = app.games.iter().find(|g| g.key == key).cloned() else {
        return;
    };
    let Ok(mut s) = Session::open(&game, &app.data, now) else {
        return;
    };
    for (buttons, frames) in walk {
        s.gb.set_buttons(*buttons);
        for _ in 0..*frames {
            s.gb.run_frame(true);
        }
    }
    s.meta.seconds = seconds;
    s.keep(now);
}

fn open(app: &mut InkApp, game: &Game, now: i64) {
    app.session = Session::open(game, &app.data, now).ok();
    app.settings.last = Some(game.key.clone());
}

pub fn scene(env: &AppEnv, name: &str) -> InkApp {
    // The sim's clock (see rosie_platform::sim).
    let now = 1_796_722_860;
    let _ = std::fs::remove_dir_all(env.data.join("saves"));
    let _ = std::fs::remove_file(env.data.join("settings.json"));
    let _ = std::fs::remove_dir_all(env.books.join("Games"));
    if name != "empty" && name != "play" {
        plant_games(&env.books);
    }
    let mut app = InkApp::from_env(env);
    if name == "empty" {
        return app;
    }
    if name == "play" {
        let room = Game::practice();
        open(&mut app, &room, now);
        app.screen = Screen::Paused;
        return app;
    }
    played(
        &app,
        "Lantern Cove (World).gbc",
        &[(button::RIGHT | button::UP, 40), (button::A, 5)],
        3 * 3600 + 12 * 60,
        now - 600,
    );
    played(
        &app,
        "Moss Runner.gb",
        &[(button::LEFT, 50), (button::B, 5)],
        47 * 60,
        now - 90_000,
    );
    played(
        &app,
        "Paper Kites.gb",
        &[(button::DOWN, 14)],
        5 * 60,
        now - 200_000,
    );
    app.settings.last = Some("Lantern Cove (World).gbc".into());
    app.rescan();
    if name == "library" {
        return app;
    }
    let game = app
        .games
        .iter()
        .find(|g| g.key == "Lantern Cove (World).gbc")
        .cloned()
        .unwrap_or_else(Game::practice);
    open(&mut app, &game, now);
    if let Some(s) = app.session.as_mut() {
        // Two slots taken, at other places in the room.
        s.gb.set_buttons(button::LEFT);
        (0..60).for_each(|_| s.gb.run_frame(true));
        s.save_slot(0, now - 86_400 * 2 - 3000);
        s.gb.set_buttons(button::DOWN | button::B);
        (0..20).for_each(|_| s.gb.run_frame(true));
        s.save_slot(1, now - 4000);
        s.gb.set_buttons(button::RIGHT | button::UP);
        (0..45).for_each(|_| s.gb.run_frame(true));
        s.gb.set_buttons(0);
        s.gb.run_frame(true);
    }
    app.screen = match name {
        "save" => Screen::Slots(true),
        "load" => Screen::Slots(false),
        "restart" => Screen::Restart,
        "settings" => Screen::Settings,
        "help" => Screen::Help,
        _ => Screen::Paused,
    };
    if matches!(app.screen, Screen::Settings | Screen::Help) {
        app.behind = Screen::Paused;
    }
    app
}
