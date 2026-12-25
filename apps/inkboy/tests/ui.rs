//! Drives the app headless on the sim platform with scripted touches and keys, then looks at
//! what it kept. Coordinates are those of the 825x1200 screen (docs/screenshots/inkboy-*.png).

use std::path::Path;

use inkboy::core::{H, W};
use inkboy::play::Session;
use inkboy::shelf::{read_shot, Game, Saves, Settings};
use inkboy::ui::{demo, InkApp};
use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};

fn env_for(root: &Path) -> AppEnv {
    let r = root.to_string_lossy().to_string();
    let d = root.join("data").to_string_lossy().to_string();
    AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(d.clone()),
        "ROSIE_PLATFORM" => Some("sim".into()),
        "ROSIE_BOOKS" => Some(format!("{r}/books")),
        _ => None,
    })
}

/// Run the app as it starts on a reader whose files are under `root`; the exit code and what
/// the power control was asked to do.
fn run(root: &Path, script: &str) -> (i32, Vec<String>) {
    // The app comes with no games: the practice room is put on the reader as a file.
    let games = root.join("books/Games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(games.join(PRACTICE_FILE), inkboy::practice::rom()).unwrap();
    // A console that was started before: its first questions are not asked again.
    let settings = root.join("data/settings.json");
    if !settings.exists() {
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(&settings, "{}").unwrap();
    }
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    let env = env_for(root);
    let code = run_with(InkApp::from_env(&env), p, env).unwrap();
    let log = h.borrow().power_log.clone();
    (code, log)
}

/// The practice room as a game file on the reader, and the key its saves are kept by.
const PRACTICE_FILE: &str = "Practice.gb";
const PRACTICE_KEY: &str = PRACTICE_FILE;

fn saves(root: &Path, key: &str) -> Saves {
    Saves::new(&root.join("data"), key)
}

fn left_at(root: &Path, key: &str) -> Vec<u8> {
    read_shot(&saves(root, key).auto_shot()).expect("a picture of where the game was left")
}

/// The practice room as it is before any button.
fn untouched() -> Vec<u8> {
    let d = tempfile::tempdir().unwrap();
    let s = Session::open(&Game::practice(), d.path(), 0).unwrap();
    (0..10).for_each(|_| s.gb().run_frame(true));
    s.shot()
}

/// Where the figure's hat is in a picture (its darkest row of four, with a lighter face under it).
fn figure(shot: &[u8]) -> (usize, usize) {
    let i = (W..W * (H - 1) - 8)
        .find(|i| {
            shot[*i..*i + 4].iter().all(|p| *p == 0)
                && shot[i + W - 1] == 0
                && shot[i + W + 4] == 0
                && !matches!(shot[i + W], 0 | 255)
                && shot[*i - 1] != 0
        })
        .expect("the figure is in the picture");
    (i % W, i / W)
}

/// The console switching on: the script's first step goes by before the console takes
/// the screen, the next starts its clock.
const BOOT: &str = "wait 10\nwait 100\nwait 1800\n";
const A: &str = "tap 712 948\n";
/// A on the shelf: the game starts, after its intro.
const OPEN: &str = "tap 712 948\nwait 2300\n";
const LEFT_TAP: &str = "tap 90 1008\n";
const DOWN_TAP: &str = "tap 190 1100\n";
const UP_TAP: &str = "tap 195 900\n";
const SELECT: &str = "tap 350 1148\n";
const RIGHT: &str = "long 290 995\n";
const UP: &str = "long 195 900\n";
/// A tap on the game's picture pauses it.
const PAUSE: &str = "tap 400 400\n";
const MENU_KEY: &str = "tap 379 916\n";
/// Rows of the pause menu, and of the save files.
const RESUME: &str = "tap 400 236\n";
const REWIND: &str = "tap 400 294\n";
const SAVE: &str = "tap 400 352\n";
const LOAD: &str = "tap 400 410\n";
const FILE_1: &str = "tap 172 434\n";
const FILE_2: &str = "tap 412 434\n";
/// The options' pages after the first, by their tabs (as PICTURE has them on the shelf).
const BUTTONS_TAB: &str = "tap 329 214\n";

#[test]
fn the_practice_room_is_played_left_and_gone_on_with() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(
        run(d.path(), &format!("{BOOT}{OPEN}{RIGHT}key home\n")).0,
        0
    );
    let first = left_at(d.path(), PRACTICE_KEY);
    let (start, moved) = (figure(&untouched()), figure(&first));
    // Held for 0.6 s: about 36 pictures, a dot each.
    assert_eq!(moved.1, start.1);
    assert!(
        (34..=40).contains(&(moved.0 - start.0)),
        "{start:?} -> {moved:?}"
    );
    assert_eq!(
        Settings::load(&d.path().join("data")).last.as_deref(),
        Some(PRACTICE_KEY)
    );
    let meta = saves(d.path(), PRACTICE_KEY).meta();
    assert!(meta.last_played > 0 && meta.slots == [None; 3]);

    // Switched on again, the shelf is at that game, and it goes on where it was.
    assert_eq!(
        run(d.path(), &format!("{BOOT}{OPEN}wait 500\nkey home\n")).0,
        0
    );
    assert_eq!(left_at(d.path(), PRACTICE_KEY), first);
    assert_eq!(run(d.path(), &format!("{BOOT}{OPEN}{UP}key home\n")).0, 0);
    let further = figure(&left_at(d.path(), PRACTICE_KEY));
    assert_eq!(further.0, moved.0);
    assert!(further.1 + 30 < moved.1);
}

#[test]
fn a_moment_is_saved_in_a_file_and_come_back_to() {
    let d = tempfile::tempdir().unwrap();
    // Walk right, save in file 1 (a note says so; a tap clears it), walk up, then load
    // the file: back to before the walk up.
    let script = format!("{BOOT}{OPEN}{RIGHT}{PAUSE}{SAVE}{FILE_1}{RESUME}{RESUME}{UP}{MENU_KEY}{LOAD}{FILE_1}wait 300\nkey home\n");
    assert_eq!(run(d.path(), &script).0, 0);
    let s = saves(d.path(), PRACTICE_KEY);
    let kept = read_shot(&s.slot_shot(0)).unwrap();
    assert!(s.slot(0).exists() && !s.slot(1).exists());
    assert!(s.meta().slots[0].is_some());
    assert_eq!(left_at(d.path(), PRACTICE_KEY), kept);

    // Without the load, the walk up shows (Back goes on playing).
    let script = format!("{BOOT}{OPEN}{UP}{MENU_KEY}key back\nwait 200\nkey home\n");
    assert_eq!(run(d.path(), &script).0, 0);
    assert!(figure(&left_at(d.path(), PRACTICE_KEY)).1 + 30 < figure(&kept).1);
    // An empty file cannot be loaded: it says so, and the game stays paused.
    let script = format!("{BOOT}{OPEN}{MENU_KEY}{LOAD}{FILE_2}wait 200\nkey home\n");
    assert_eq!(run(d.path(), &script).0, 0);
}

#[test]
fn the_rewind_goes_back_and_the_game_plays_on_from_there() {
    let d = tempfile::tempdir().unwrap();
    // Stand still for a while (moments are kept), walk right, then rewind all the way.
    let script = format!(
        "{BOOT}{OPEN}wait 1500\n{RIGHT}{PAUSE}{REWIND}{}{A}wait 300\nkey home\n",
        LEFT_TAP.repeat(12)
    );
    assert_eq!(run(d.path(), &script).0, 0);
    let (start, now) = (
        figure(&untouched()),
        figure(&left_at(d.path(), PRACTICE_KEY)),
    );
    assert_eq!(now, start, "back where it stood before the walk");
    // Without the rewind, it is where the walk took it.
    let d = tempfile::tempdir().unwrap();
    let script = format!(
        "{BOOT}{OPEN}wait 1500\n{RIGHT}{PAUSE}{REWIND}key back\nkey back\nwait 300\nkey home\n"
    );
    assert_eq!(run(d.path(), &script).0, 0);
    assert!(figure(&left_at(d.path(), PRACTICE_KEY)).0 > start.0 + 30);
}

#[test]
fn the_rewind_key_held_goes_back_and_let_go_plays_on() {
    // REWIND KEY: HOLD. Stand a while, walk right, then hold the key (bottom left).
    let walk = |held: &str| {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("data")).unwrap();
        std::fs::write(
            d.path().join("data/settings.json"),
            r#"{"rewind_hold":true}"#,
        )
        .unwrap();
        let script = format!("{BOOT}{OPEN}wait 1500\n{RIGHT}{held}wait 100\nkey home\n");
        assert_eq!(run(d.path(), &script).0, 0);
        figure(&left_at(d.path(), PRACTICE_KEY))
    };
    let (walked, back) = (walk(""), walk("long 70 1165\n"));
    assert!(back.0 + 10 < walked.0, "{back:?} is back from {walked:?}");
}

#[test]
fn games_in_the_books_folder_are_on_the_shelf_and_a_broken_file_says_so() {
    let d = tempfile::tempdir().unwrap();
    demo::plant_games(&d.path().join("books"));
    std::fs::write(
        d.path().join("books/Games/Aaa broken.gb"),
        b"this is not a game",
    )
    .unwrap();
    let app = InkApp::from_env(&env_for(d.path()));
    let names: Vec<_> = app.con.games.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Aaa broken",
            "Clockwork Pond",
            "Lantern Cove",
            "Moss Runner",
            "Nine Bells",
            "Paper Kites",
            "Practice room",
            "Tiny Orchard",
        ]
    );

    // The first box is the broken file: it does not start, and nothing is kept for it.
    assert_eq!(
        run(d.path(), &format!("{BOOT}{OPEN}wait 200\nkey home\n")).0,
        0
    );
    assert!(!d.path().join("data/saves").exists());
    // The shelf under it is the colour games': its first starts, and the shelf is at it
    // afterwards.
    assert_eq!(
        run(
            d.path(),
            &format!("{BOOT}{DOWN_TAP}wait 400\n{OPEN}wait 800\n{RIGHT}key home\n")
        )
        .0,
        0
    );
    assert!(saves(d.path(), "Clockwork Pond.gbc").auto().exists());
    assert_eq!(
        Settings::load(&d.path().join("data")).last.as_deref(),
        Some("Clockwork Pond.gbc")
    );
    assert!(figure(&left_at(d.path(), "Clockwork Pond.gbc")).0 > figure(&untouched()).0 + 30);
}

#[test]
fn a_game_starts_after_its_intro_and_a_button_skips_it() {
    let d = tempfile::tempdir().unwrap();
    // A starts the practice room's intro; A again skips it, and the figure walks right.
    assert_eq!(
        run(
            d.path(),
            &format!("{BOOT}{A}wait 300\n{A}{RIGHT}key home\n")
        )
        .0,
        0
    );
    assert!(figure(&left_at(d.path(), PRACTICE_KEY)).0 > figure(&untouched()).0 + 5);
}

#[test]
fn the_options_are_on_the_console_too() {
    let d = tempfile::tempdir().unwrap();
    // SELECT on the shelf: the options; the BUTTONS page by its tab, down to the page
    // keys, and switch them.
    let script =
        format!("{BOOT}{SELECT}{BUTTONS_TAB}{DOWN_TAP}{DOWN_TAP}{DOWN_TAP}{A}wait 200\nkey home\n");
    assert_eq!(run(d.path(), &script).0, 0);
    assert!(!Settings::load(&d.path().join("data")).page_keys);
}

/// The picture's MODE changed, then START FRESH: chosen once it only asks, chosen again
/// the picture is as it came.
#[test]
fn start_fresh_puts_the_picture_back_when_chosen_twice() {
    // MODE on to SPEEDY (a sharp picture: FRAME is a row too); down to START FRESH.
    let changed = format!("{BOOT}{SELECT}{A}{}", DOWN_TAP.repeat(6));
    let d = tempfile::tempdir().unwrap();
    assert_eq!(
        run(d.path(), &format!("{changed}{A}wait 200\nkey home\n")).0,
        0
    );
    let s = Settings::load(&d.path().join("data"));
    assert!(s.sharp && s.half_lines, "asked only");
    let d = tempfile::tempdir().unwrap();
    assert_eq!(
        run(d.path(), &format!("{changed}{A}{A}wait 200\nkey home\n")).0,
        0
    );
    let s = Settings::load(&d.path().join("data"));
    let as_it_came = Settings::default();
    assert_eq!(
        (s.sharp, s.half_lines, s.fast),
        (as_it_came.sharp, as_it_came.half_lines, as_it_came.fast)
    );
    // The cursor moved away and back: it asks again.
    let d = tempfile::tempdir().unwrap();
    let script = format!("{changed}{A}{UP_TAP}{DOWN_TAP}{A}wait 200\nkey home\n");
    assert_eq!(run(d.path(), &script).0, 0);
    assert!(Settings::load(&d.path().join("data")).half_lines);
}

#[test]
fn the_album_and_the_card_are_looked_at_and_left() {
    let d = tempfile::tempdir().unwrap();
    // A screenshot, as the camera key leaves them.
    let shots = d.path().join("books/Screenshots");
    std::fs::create_dir_all(&shots).unwrap();
    let mut file = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut file, 6, 4);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&[90; 6 * 4 * 3])
            .unwrap();
    }
    std::fs::write(shots.join("Practice 001.png"), file).unwrap();
    // (A keyboard's keys: X is A, Z is B, the arrows.)
    let (a, b, right) = ("typed 45 -\n", "typed 44 -\n", "typed 106 -\n");
    // Down to the console's own shelf, and along it to the album: into it, on to the next
    // picture (the same, of one), that one large and small again, and back. The box
    // after it is the player's card: into it, and any button leaves it. The console is
    // still on: the page keys are switched in its options.
    let script = format!(
        "{BOOT}{DOWN_TAP}wait 400\n{right}wait 700\n{a}{right}{a}{b}{b}{right}wait 700\n{a}{a}{SELECT}{BUTTONS_TAB}{}{a}wait 200\nkey home\n",
        DOWN_TAP.repeat(3)
    );
    let (code, power) = run(d.path(), &script);
    assert_eq!(code, 0);
    assert!(power.is_empty(), "{power:?}");
    assert!(!Settings::load(&d.path().join("data")).page_keys);
}

#[test]
fn keys_and_a_keyboard_play_too() {
    let d = tempfile::tempdir().unwrap();
    // Enter starts the game; arrow right five times, the menu key and Enter to go on,
    // arrow up, Esc for the menu, then Home.
    let script = format!(
        "{BOOT}key enter\nwait 2300\n{}key menu\nkey enter\n{}typed 1 -\nkey home\n",
        "typed 106 -\n".repeat(5),
        "typed 103 -\n".repeat(5)
    );
    assert_eq!(run(d.path(), &script).0, 0);
    let (start, now) = (
        figure(&untouched()),
        figure(&left_at(d.path(), PRACTICE_KEY)),
    );
    // Each press is held for 50 ms: three pictures, a dot each.
    assert!(
        (13..=18).contains(&(now.0 - start.0)) && (13..=18).contains(&(start.1 - now.1)),
        "{start:?} -> {now:?}"
    );
}

#[test]
fn the_power_key_sleeps_and_the_game_goes_on() {
    let d = tempfile::tempdir().unwrap();
    let (code, power) = run(
        d.path(),
        &format!("{BOOT}{OPEN}{RIGHT}key power\n{UP}key home\n"),
    );
    assert_eq!(code, 0);
    assert!(power.iter().any(|p| p.contains("suspend")), "{power:?}");
    let (start, now) = (
        figure(&untouched()),
        figure(&left_at(d.path(), PRACTICE_KEY)),
    );
    assert!(now.0 > start.0 + 30 && now.1 + 30 < start.1);
}

#[test]
fn every_scene_and_its_script_runs() {
    for entry in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("sim")).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let scene = text
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("# INKBOY_DEMO="))
            .unwrap_or_else(|| panic!("{} names no scene", path.display()));
        let d = tempfile::tempdir().unwrap();
        let env = env_for(d.path());
        let (p, h) = headless_in(d.path());
        h.borrow_mut().script = parse_script(&text).unwrap();
        assert_eq!(
            run_with(demo::scene(&env, scene), p, env).unwrap(),
            0,
            "{}",
            path.display()
        );
    }
}

/// Everything on the console's screen (the shelf, the menus, the game) goes out tile by
/// tile in the quick mode, in black and white. It stays so when it stands still: it is
/// never cleaned into greys, and never flashed. The mode is left when the console is.
#[test]
fn the_screen_moves_in_tiles_and_never_turns_to_greys() {
    use rosie_app::rosie_platform::Waveform;
    let d = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(d.path());
    h.borrow_mut().script = parse_script(&format!(
        "{BOOT}{OPEN}{RIGHT}{UP}{RIGHT}wait 1500\ntap 800 1190\nwait 1500\n{PAUSE}wait 1500\n{RESUME}{RIGHT}wait 1500\nkey home\n"
    ))
    .unwrap();
    let env = env_for(d.path());
    assert_eq!(run_with(InkApp::from_env(&env), p, env).unwrap(), 0);
    let s = h.borrow();
    assert!(!s.game, "the game mode is left with the console");
    let pic = inkboy::pad::PICTURE;
    let inside = |r: &rosie_app::rosie_ui::Rect| {
        r.x >= pic.x && r.y >= pic.y && r.right() <= pic.right() && r.bottom() <= pic.bottom()
    };
    let tiled = |r: &rosie_app::rosie_ui::Rect| {
        (r.x - pic.x) % 40 == 0 && (r.y - pic.y) % 40 == 0 && r.w % 40 == 0 && r.h % 40 == 0
    };
    let is_quick = |w: Waveform| matches!(w, Waveform::Fast | Waveform::A2 | Waveform::Du);
    let quick: Vec<_> = s
        .refreshes
        .iter()
        .filter(|r| is_quick(r.waveform) && inside(&r.rect))
        .collect();
    assert!(!quick.is_empty(), "what moves goes out in the quick mode");
    assert!(quick.iter().all(|r| tiled(&r.rect) && !r.full));
    // The figure is small: its steps are sent as small parts of the picture.
    assert!(quick
        .iter()
        .any(|r| r.rect.w * r.rect.h < pic.w * pic.h / 4));
    // After the first picture, the screen is never sent in a grey mode, though it stood
    // still for a second and a half three times, and paused and went on.
    let first_quick = s
        .refreshes
        .iter()
        .position(|r| is_quick(r.waveform) && inside(&r.rect))
        .unwrap();
    assert!(
        s.refreshes[first_quick..]
            .iter()
            .filter(|r| r.rect.intersect(&pic).w > 0)
            .all(|r| is_quick(r.waveform)),
        "{:?}",
        s.refreshes
    );
}

/// A button held is drawn going down, and coming up when let go: only that button's part
/// of the screen is sent, in the quick mode, never over the picture.
#[test]
fn buttons_go_down_and_come_up() {
    use rosie_app::rosie_platform::Waveform;
    let d = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(d.path());
    h.borrow_mut().script = parse_script(&format!(
        "{BOOT}{OPEN}{RIGHT}wait 300\n{A}wait 300\nkey home\n"
    ))
    .unwrap();
    let env = env_for(d.path());
    assert_eq!(run_with(InkApp::from_env(&env), p, env).unwrap(), 0);
    let s = h.borrow();
    let pic = inkboy::pad::PICTURE;
    let pressed: Vec<_> = s
        .refreshes
        .iter()
        .filter(|r| r.rect.y >= 860 && matches!(r.waveform, Waveform::Fast | Waveform::A2))
        .collect();
    let over = |x: i32, y: i32| pressed.iter().filter(|r| r.rect.contains(x, y)).count();
    // The pad (down, up) and A (down, up; the A that started the game is let go of).
    assert!(over(190, 1003) >= 2, "{pressed:?}");
    assert!(over(712, 948) >= 2, "{pressed:?}");
    assert!(pressed
        .iter()
        .all(|r| !r.full && r.rect.intersect(&pic).is_empty()));
    // Not the whole row of buttons each time: B was not touched.
    assert_eq!(over(566, 1048), 0);
}

/// A cheat switched on keeps memory at its value after every picture, comes back on when
/// the game is opened again, and is gone when switched off.
#[test]
fn a_cheat_keeps_memory_at_its_value() {
    use inkboy::cheats::Found;
    use inkboy::play::Session;
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let game = inkboy::shelf::Game::practice();
    let text = "cheats = 1\ncheat0_desc = \"Lucky\"\ncheat0_code = \"0177F0DF\"\n";
    std::fs::create_dir_all(data.join("cheats")).unwrap();
    std::fs::write(data.join("cheats").join(format!("{}.cht", game.key)), text).unwrap();
    let mut s = Session::open(&game, &data, 0).unwrap();
    assert!(matches!(&s.cheats, Some(Found::List(l)) if l.len() == 1));
    let read = |s: &Session| s.gb().m.mem_read(0xDFF0, 1);
    s.step(0, false);
    assert_ne!(read(&s), 0x77);
    s.toggle_cheat(0);
    s.step(0, false);
    assert_eq!(read(&s), 0x77);
    assert_eq!(s.cheats_on(), 1);
    drop(s);
    let mut s = Session::open(&game, &data, 0).unwrap();
    s.gb().m.mem_write(0xDFF0, 1, 0);
    s.step(0, false);
    assert_eq!(read(&s), 0x77, "on again");
    s.toggle_cheat(0);
    s.gb().m.mem_write(0xDFF0, 1, 0);
    s.step(0, false);
    assert_eq!(read(&s), 0);
}

/// An achievement comes true on the real console once its memory is as its condition says,
/// and not in the picture it was switched on in; a loaded moment starts it over.
#[test]
fn an_achievement_comes_true_when_its_memory_says_so() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let mut s = Session::open(&Game::practice(), &data, 0).unwrap();
    s.gb().m.mem_write(0xDFF0, 1, 0x42);
    assert_eq!(
        s.set_cheevos(vec![(7, "0xHdff0=66".into()), (8, "ff0000=1".into())]),
        1,
        "floats are left out"
    );
    s.step(0, false);
    assert!(s.take_earned().is_empty(), "true from the start: it waits");
    s.gb().m.mem_write(0xDFF0, 1, 0);
    s.step(0, false);
    assert!(s.take_earned().is_empty());
    s.gb().m.mem_write(0xDFF0, 1, 0x42);
    s.step(0, false);
    assert_eq!(s.take_earned(), [7]);
    s.step(0, false);
    assert!(s.take_earned().is_empty(), "once");
}

/// The camera beside MENU saves the picture, in colour and three times as large, in the
/// books folder; the next one gets the next number.
#[test]
fn the_camera_saves_the_picture() {
    let d = tempfile::tempdir().unwrap();
    let script =
        format!("{BOOT}{OPEN}{RIGHT}tap 445 916\nwait 300\ntap 445 916\nwait 300\nkey home\n");
    assert_eq!(run(d.path(), &script).0, 0);
    let dir = d.path().join("books/Screenshots");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["Practice 001.png", "Practice 002.png"]);
    let bytes = std::fs::read(dir.join(&names[0])).unwrap();
    let png = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    assert_eq!(
        (png.info().width, png.info().height),
        (W as u32 * 3, H as u32 * 3)
    );
}
