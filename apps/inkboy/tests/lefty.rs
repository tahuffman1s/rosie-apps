//! The buttons moved to the left hand, in a program of its own: the hand is the whole
//! program's, and the other tests tap where the right hand's buttons are.

use std::path::Path;

use inkboy::shelf::{read_shot, Saves, Settings};
use inkboy::ui::InkApp;
use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};

fn run(root: &Path, script: &str) -> i32 {
    let games = root.join("books/Games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(games.join("Practice.gb"), inkboy::practice::rom()).unwrap();
    let (r, d) = (
        root.to_string_lossy().to_string(),
        root.join("data").to_string_lossy().to_string(),
    );
    let env = AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(d.clone()),
        "ROSIE_PLATFORM" => Some("sim".into()),
        "ROSIE_BOOKS" => Some(format!("{r}/books")),
        _ => None,
    });
    // A console that was started before: its first questions are not asked again.
    let settings = root.join("data/settings.json");
    if !settings.exists() {
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(&settings, "{}").unwrap();
    }
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(InkApp::from_env(&env), p, env).unwrap()
}

#[test]
fn the_buttons_go_to_the_left_hand() {
    let d = tempfile::tempdir().unwrap();
    // SELECT, the BUTTONS page by its tab, down to its last row, LEFT-HANDED, and on.
    // Back to the shelf (a keyboard's Z is B), and A, now on the left, starts the game.
    let (boot, select, tab, down, a, b) = (
        "wait 10\nwait 100\nwait 1800\n",
        "tap 350 1148\n",
        "tap 329 214\n",
        "tap 190 1100\n",
        "tap 712 948\n",
        "typed 44 -\n",
    );
    let script = format!(
        "{boot}{select}{tab}{}{a}wait 200\n{b}wait 200\ntap 113 948\nwait 2900\nwait 500\nkey home\n",
        down.repeat(5)
    );
    assert_eq!(run(d.path(), &script), 0);
    assert!(Settings::load(&d.path().join("data")).lefty);
    // The game was opened, and left: its picture is kept.
    read_shot(&Saves::new(&d.path().join("data"), "Practice.gb").auto_shot())
        .expect("the game was played");
}
