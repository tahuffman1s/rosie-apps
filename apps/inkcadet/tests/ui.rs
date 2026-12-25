//! The app driven in the sim. What needs a table runs only with one of your own, named by
//! `INKCADET_TEST_DAT` (see `engine.rs`); none is in this repository.

use std::path::Path;

use inkcadet::app::App;
use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::rosie_platform::SoftKey;
use rosie_app::{parse_script, run_with, AppEnv};

fn run(root: &Path, script: &str, then: &[SoftKey]) -> (i32, SimHandle) {
    std::fs::create_dir_all(root.join("books")).unwrap();
    let keyboard = root.join("keyboard");
    std::fs::write(&keyboard, "").unwrap();
    let (p, h) = headless_in(root);
    let mut script = parse_script(script).unwrap();
    let mut t = script
        .iter()
        .flatten()
        .map(|e| e.time_ms())
        .max()
        .unwrap_or(0);
    for k in then {
        t += 100;
        script.push_back(vec![k.event(t)]);
    }
    h.borrow_mut().script = script;
    let r = root.to_string_lossy().to_string();
    let env = AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(format!("{r}/data")),
        "ROSIE_PLATFORM" => Some("sim".into()),
        "ROSIE_BOOKS" => Some(format!("{r}/books")),
        "ROSIE_KEYBOARD" => Some(format!("{r}/keyboard")),
        _ => None,
    });
    let code = run_with(App::default(), p, env).unwrap();
    (code, h)
}

#[test]
fn without_a_table_it_says_what_is_missing_and_closes() {
    let d = tempfile::tempdir().unwrap();
    let (code, h) = run(d.path(), "wait 500\n", &[]);
    assert_eq!(code, 0);
    let s = h.borrow().screen.clone();
    assert!(
        s.iter().filter(|p| **p == 255).count() > 100_000,
        "a dialog"
    );
    // Its Exit button, and Home; what is typed or touched beside it does nothing.
    let end =
        "wait 300\ntap 300 1000\ntap 700 1000\nkey pageback\ntyped 60 -\nkey home\nwait 9000\n";
    let (code, _) = run(d.path(), end, &[]);
    assert_eq!(code, 0);
    assert!(!d.path().join("data/scores-3dpb.txt").exists());
}

/// (Best with `--release`: it is many minutes of play.) Plays blindly until the three balls are gone, then names the score on Rosie's keyboard.
#[test]
fn a_game_ends_with_a_name_from_rosies_keyboard() {
    let Some(dat) = std::env::var_os("INKCADET_TEST_DAT") else {
        eprintln!("skipped: INKCADET_TEST_DAT names no data file");
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let books = d.path().join("books");
    std::fs::create_dir_all(&books).unwrap();
    let dat = Path::new(&dat);
    std::fs::copy(dat, books.join(dat.file_name().unwrap())).unwrap();
    let mut script = "wait 500\nkey back\n".to_string();
    // The plunger only: no flipper keeps the ball.
    for i in 0..400 {
        script += &format!("swipe 789 790 789 1080\nwait {}\n", 2000 + i * 37 % 500);
    }
    let mut keys = vec![SoftKey::Backspace; 20];
    keys.extend([
        SoftKey::Char('A'),
        SoftKey::Char('d'),
        SoftKey::Char('a'),
        SoftKey::Enter,
    ]);
    let (code, _) = run(d.path(), &script, &keys);
    assert_eq!(code, 0);
    let said = std::fs::read_to_string(d.path().join("keyboard")).unwrap();
    assert!(said.starts_with("show 800 0 OK\nhide\n"), "{said}");
    let scores: String = std::fs::read_dir(d.path().join("data"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("scores-"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    assert!(scores.trim_end().ends_with("\tAda"), "{scores}");
}
