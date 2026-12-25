//! Demo scenes: screenshots in the sim, and the starting points of the UI tests.
//!
//! Scenes: boot (switching on), empty, shelf, info, play, menu, save, load, rewind,
//! restart, options, cheats, achievements, popup, login, phone. The console is already on in each but the first, at the screen of its name.
//!
//! The "games" of the scenes are copies of the practice room under made-up names: there is
//! no game in this repository but that one.

use std::path::Path;

use rosie_app::AppEnv;

use super::InkApp;
use crate::console::{Console, Mode};
use crate::machine::button;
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

/// Kept database lists that know the made-up Lantern Cove (made up too).
fn plant_lists(data: &Path) {
    let crc = crate::meta::crc32(&game_file(true));
    let dir = data.join("meta").join("Nintendo - Game Boy Color");
    let _ = std::fs::create_dir_all(&dir);
    for (field, line) in [
        ("developer", "developer \"Little Lamp Works\""),
        ("publisher", "publisher \"Inkboy Press\""),
        ("releaseyear", "releaseyear \"2001\""),
        ("genre", "genre \"Action-Adventure\""),
        ("maxusers", "users 1"),
    ] {
        let text = format!(
            "game (\n\tcomment \"Lantern Cove (World)\"\n\t{line}\n\trom ( crc {crc:08X} )\n)\n"
        );
        let _ = std::fs::write(dir.join(format!("{field}.dat")), text);
    }
}

/// Pictures of the made-up achievements (made up too).
const BADGES: [[&str; 8]; 4] = [
    [
        "  ####  ", " #----# ", "#-o--o-#", "#------#", "#-#--#-#", "#--##--#", " #----# ",
        "  ####  ",
    ],
    [
        "   ##   ", "  #oo#  ", "  #oo#  ", " ###### ", " #o--o# ", " #o--o# ", " ###### ",
        "  #  #  ",
    ],
    [
        "#      #", " #    # ", "  #oo#  ", " #oooo# ", " #oooo# ", "  #oo#  ", " #    # ",
        "#      #",
    ],
    [
        "   #    ", "  ###   ", " #####  ", "#######+", "  ###   ", "  ###   ", "  ###   ",
        "  ###   ",
    ],
];

/// A badge as greys, 64 by 64.
fn badge(rows: &[&str; 8]) -> rosie_app::rosie_ui::canvas::GreyImage {
    let mut c = rosie_app::rosie_ui::canvas::Canvas::new(64, 64);
    c.pixels.fill(255);
    crate::pixel::sprite(&mut c, rows, 0, 0, 8);
    rosie_app::rosie_ui::canvas::GreyImage {
        width: 64,
        height: 64,
        pixels: c.pixels,
    }
}

/// A kept set of achievements for the made-up Lantern Cove (made up too), three earned.
fn plant_cheevos(data: &Path) {
    let hash = crate::retro::hex(&crate::retro::md5(&game_file(true)));
    let a =
        |id: u32, title: &str, desc: &str, points: u32, earned: bool| crate::retro::Achievement {
            id,
            title: title.into(),
            description: desc.into(),
            points,
            badge: format!("{:05}", (id - 1) % 4 + 1),
            // Memory nothing in the practice room sets.
            mem: format!("0xH{:04x}=255", 0xDF00 + id),
            earned,
        };
    let set = crate::retro::Set {
        game_id: 1,
        title: "Lantern Cove".into(),
        hash,
        achievements: vec![
            a(1, "First Steps", "Walk out of the lighthouse", 1, true),
            a(
                2,
                "Lamplighter",
                "Light the lantern on the pier before the fog comes in",
                10,
                true,
            ),
            a(
                3,
                "Fog Walker",
                "Cross the cove at night without a light",
                25,
                false,
            ),
            a(4, "Old Salt", "Catch every kind of fish", 25, true),
            a(5, "Keeper Of Keys", "Find all seven keys", 10, false),
            a(6, "Last Island", "Reach the last island", 50, false),
            a(7, "Night Owl", "Stay up until dawn", 5, false),
        ],
    };
    crate::retro::keep_set(data, &set);
}

/// A kept list of cheats for a made-up game (made up too): memory nothing in the practice
/// room uses.
fn plant_cheats(data: &Path, key: &str) {
    let names = [
        "Infinite Lives",
        "Infinite Lantern Oil",
        "Max Gold Coins",
        "Walk Through Walls",
        "Moon Jump (Hold A)",
        "Never Get Lost In The Fog Of The Cove",
        "Have All Keys",
        "Fish Bite Every Cast",
        "Start On The Last Island",
        "Night Never Falls",
    ];
    let mut text = format!("cheats = {}\n", names.len());
    for (i, n) in names.iter().enumerate() {
        text.push_str(&format!("\ncheat{i}_desc = \"{n}\"\ncheat{i}_code = \"01{:02X}{:02X}DF\"\ncheat{i}_enable = false\n", 9 + i, 0x80 + i));
    }
    let _ = std::fs::create_dir_all(data.join("cheats"));
    let _ = std::fs::write(data.join("cheats").join(format!("{key}.cht")), text);
}

/// Play a game for a while without a screen, so it has a place, a picture and a play time.
fn played(con: &Console, key: &str, walk: &[(u16, u32)], seconds: u64, now: i64) {
    let Some(game) = con.games.iter().find(|g| g.key == key).cloned() else {
        return;
    };
    let Ok(mut s) = Session::open(&game, &con.data, now) else {
        return;
    };
    for (buttons, frames) in walk {
        for _ in 0..*frames {
            s.step(*buttons, true);
        }
    }
    s.meta.seconds = seconds;
    s.keep(now);
}

fn open(con: &mut Console, game: &Game, now: i64) {
    con.session = Session::open(game, &con.data, now).ok();
    con.settings.last = Some(game.key.clone());
}

pub fn scene(env: &AppEnv, name: &str) -> InkApp {
    // The sim's clock (see rosie_platform::sim).
    let now = 1_796_722_860;
    let _ = std::fs::remove_dir_all(env.data.join("saves"));
    let _ = std::fs::remove_dir_all(env.data.join("art"));
    let _ = std::fs::remove_dir_all(env.data.join("meta"));
    let _ = std::fs::remove_dir_all(env.data.join("cheats"));
    let _ = std::fs::remove_dir_all(env.data.join("ra"));
    let _ = std::fs::remove_file(env.data.join("settings.json"));
    let _ = std::fs::remove_dir_all(env.books.join("Games"));
    if name != "empty" && name != "play" && name != "file" {
        plant_games(&env.books);
    }
    let mut con = Console::from_env(env);
    con.settings.greeted = name != "hello";
    // INKBOY_DEMO_FRAME: a sharp picture in that frame; INKBOY_DEMO_SHELL: that body.
    let number = |var: &str| std::env::var(var).ok().and_then(|v| v.parse::<u8>().ok());
    if let Some(frame) = number("INKBOY_DEMO_FRAME") {
        con.settings.sharp = true;
        con.settings.frame = frame;
    }
    if let Some(shell) = number("INKBOY_DEMO_SHELL") {
        con.settings.secret = true;
        con.settings.shell = shell;
    }
    con.apply_options();
    con.mode = Mode::Shelf;
    if name == "empty" {
        return InkApp::with(con);
    }
    if name == "file" {
        // A game file of one's own, named by INKBOY_DEMO_FILE, playing.
        let path = std::path::PathBuf::from(std::env::var("INKBOY_DEMO_FILE").unwrap_or_default());
        if let Some(game) = crate::shelf::game_at(&path) {
            open(&mut con, &game, now);
            con.mode = Mode::Play;
        }
        return InkApp::with(con);
    }
    if name == "play" {
        let room = Game::practice();
        open(&mut con, &room, now);
        con.mode = Mode::Play;
        return InkApp::with(con);
    }
    played(
        &con,
        "Lantern Cove (World).gbc",
        &[(button::RIGHT | button::UP, 40), (button::A, 5)],
        3 * 3600 + 12 * 60,
        now - 600,
    );
    played(
        &con,
        "Moss Runner.gb",
        &[(button::LEFT, 50), (button::B, 5)],
        47 * 60,
        now - 90_000,
    );
    played(
        &con,
        "Paper Kites.gb",
        &[(button::DOWN, 14)],
        5 * 60,
        now - 200_000,
    );
    con.settings.last = Some("Lantern Cove (World).gbc".into());
    con.rescan();
    if name == "hello" {
        con.go(Mode::Hello(0));
        return InkApp::with(con);
    }
    if name == "card" {
        for d in [0, 1, 2, 4, 5, 8, 9, 10, 13] {
            con.settings.days.insert(now / 86_400 - d);
        }
        con.settings.since = now - 86_400 * 40;
        con.go(Mode::Card);
        return InkApp::with(con);
    }
    if name == "doodle" {
        con.go(Mode::Doodle);
        return InkApp::with(con);
    }
    if name == "boot" {
        con.mode = Mode::Boot;
        return InkApp::with(con);
    }
    if name == "shelf" {
        return InkApp::with(con);
    }
    if name == "options" {
        con.mode = Mode::Options;
        return InkApp::with(con);
    }
    if let Some(page) = name.strip_prefix("options-") {
        // A page of the options, the cursor on its `INKBOY_DEMO_ROW`th row; over the game
        // file named by INKBOY_DEMO_FILE, when there is one.
        let path = std::path::PathBuf::from(std::env::var("INKBOY_DEMO_FILE").unwrap_or_default());
        if let Some(game) = crate::shelf::game_at(&path) {
            open(&mut con, &game, now);
        }
        con.show_page(
            &page.to_uppercase(),
            std::env::var("INKBOY_DEMO_ROW")
                .ok()
                .and_then(|r| r.parse().ok())
                .unwrap_or(0),
        );
        return InkApp::with(con);
    }
    if name == "info" {
        plant_lists(&env.data);
        con.mode = Mode::Info;
        return InkApp::with(con);
    }
    let game = con
        .games
        .iter()
        .find(|g| g.key == "Lantern Cove (World).gbc")
        .cloned()
        .unwrap_or_else(Game::practice);
    open(&mut con, &game, now);
    if name == "start" {
        con.go(Mode::Start);
        con.boot_ms = 0;
        return InkApp::with(con);
    }
    if let Some(s) = con.session.as_mut() {
        // Two slots taken, at other places in the room; a walk to go back over.
        for _ in 0..60 {
            s.step(button::LEFT, true);
        }
        s.save_slot(0, now - 86_400 * 2 - 3000);
        for _ in 0..20 {
            s.step(button::DOWN | button::B, true);
        }
        s.save_slot(1, now - 4000);
        for _ in 0..240 {
            s.step(button::RIGHT | button::UP, true);
        }
        s.step(0, true);
    }
    con.go(match name {
        "save" => Mode::Slots(true),
        "load" => Mode::Slots(false),
        "restart" => Mode::Restart,
        "rewind" => Mode::Rewind(0),
        "cheats" => Mode::Cheats,
        "achievements" => Mode::Achievements,
        "popup" => Mode::Play,
        "notice" => Mode::Notice,
        "album" => Mode::Album(0),
        _ => Mode::Menu,
    });
    if matches!(name, "achievements" | "popup") {
        plant_cheevos(&env.data);
        con.ra = Some(crate::retro::Login {
            user: "Player".into(),
            token: "made-up".into(),
        });
        for (i, b) in BADGES.iter().enumerate() {
            con.badges.insert(format!("{:05}", i + 1), badge(b));
        }
    }
    if name == "popup" {
        con.popups.push_back(crate::popup::Popup {
            head: "\u{2605} ACHIEVEMENT! \u{2605}".into(),
            title: "Lamplighter".into(),
            foot: "+10 POINTS".into(),
            badge: Some(badge(&BADGES[1])),
        });
    }
    if name == "poster" {
        con.poster = true;
    }
    if name == "album" {
        // Three screenshots taken along the way.
        let _ = std::fs::remove_dir_all(env.books.join("Screenshots"));
        if let Some(s) = con.session.as_mut() {
            for _ in 0..3 {
                for _ in 0..50 {
                    s.step(button::LEFT | button::DOWN, true);
                }
                let _ = s.screenshot(&env.books);
            }
        }
        con.find_album();
    }
    if matches!(name, "login" | "phone") {
        con.sim = true;
        con.open_login();
    }
    if name == "cheats" {
        plant_cheats(&env.data, &game.key);
        if let Some(s) = con.session.as_mut() {
            let list = crate::cheats::kept(&env.data, &game).unwrap_or_default();
            s.set_cheats(crate::cheats::Found::List(list));
            s.toggle_cheat(0);
            s.toggle_cheat(3);
        }
    }
    if let (Mode::Rewind(_), Some(s)) = (con.mode, con.session.as_mut()) {
        s.remember();
        con.mode = Mode::Rewind(s.rewind.len() / 3);
    }
    con.cursor = match name {
        "save" | "load" => 1,
        _ => 0,
    };
    InkApp::with(con)
}
