//! Drives the app headless on the sim platform with scripted touches and keys, then looks at
//! what it saved. Coordinates are those of the 825x1200 screen (docs/screenshots/hiddenword-*.png).

use std::path::Path;

use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_hiddenword::game::State;
use rosie_hiddenword::store::Save;
use rosie_hiddenword::ui::demo::{self, DAY};
use rosie_hiddenword::ui::WordApp;
use rosie_hiddenword::words::{self, Rng};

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

fn run(root: &Path, app: WordApp, script: &str) -> i32 {
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(app, p, env_for(root)).unwrap()
}

/// The app as it starts, on the day of the demo scenes.
fn fresh(root: &Path) -> WordApp {
    let mut app = WordApp::new(&env_for(root), Rng::seeded(5));
    app.fix_day(Some(DAY));
    app
}

fn saved(root: &Path) -> Save {
    Save::load(&root.join("data/state.json"))
}

/// Taps on the on-screen keyboard (drawn by the app in the sim) that type `word` and press
/// the Guess key.
fn taps(word: &str) -> String {
    let mut s = String::new();
    for c in word.chars() {
        let (x, y) = if let Some(i) = "qwertyuiop".find(c) {
            (8.0 + i as f32 * 81.5 + 37.0, 922)
        } else if let Some(i) = "asdfghjkl".find(c) {
            (8.0 + i as f32 * 90.56 + 42.0, 1000)
        } else {
            let i = "zxcvbnm".find(c).unwrap() + 1;
            (8.0 + i as f32 * 81.5 + 37.0, 1078)
        };
        s.push_str(&format!("tap {} {y}\n", x as i32));
    }
    s + "tap 758 1156\n"
}

/// The same from a USB keyboard: the characters, then Enter.
fn typed(word: &str) -> String {
    word.chars()
        .map(|c| format!("typed 30 {c}\n"))
        .collect::<String>()
        + "typed 28 -\n"
}

const DAILY_ROW: &str = "tap 300 168\n";
const PRACTICE_ROW: &str = "tap 300 265\n";

#[test]
fn the_word_of_the_day_is_found_with_the_on_screen_keyboard() {
    let d = tempfile::tempdir().unwrap();
    let word = words::daily(DAY);
    let other = if word == "stone" { "brake" } else { "stone" };
    let script = format!("{DAILY_ROW}{}{}key home\n", taps(other), taps(word));
    assert_eq!(run(d.path(), fresh(d.path()), &script), 0);
    let s = saved(d.path());
    let g = s.daily.unwrap();
    assert_eq!(
        (g.answer.as_str(), g.day, g.state()),
        (word, Some(DAY), State::Won)
    );
    assert_eq!(g.guesses, [other, word]);
    assert_eq!(
        (
            s.daily_stats.played,
            s.daily_stats.won,
            s.daily_stats.streak,
            s.daily_stats.dist[1]
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(s.practice_stats.played, 0);

    // Coming back the same day shows the finished round; nothing is counted twice.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            &format!("{DAILY_ROW}{}key back\nkey back\n", taps("stone"))
        ),
        0
    );
    assert_eq!(saved(d.path()).daily_stats.played, 1);
    // The next day has another word and a fresh round.
    let mut app = fresh(d.path());
    app.fix_day(Some(DAY + 1));
    assert_eq!(run(d.path(), app, &format!("{DAILY_ROW}key home\n")), 0);
    let g = saved(d.path()).daily.unwrap();
    assert_eq!(
        (g.answer.as_str(), g.day, g.guesses.len()),
        (words::daily(DAY + 1), Some(DAY + 1), 0)
    );
}

#[test]
fn a_practice_round_is_typed_lost_and_followed_by_another() {
    let d = tempfile::tempdir().unwrap();
    // Start a practice round and leave: the word is chosen and kept.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            &format!("{PRACTICE_ROW}key home\n")
        ),
        0
    );
    let word = saved(d.path()).practice.unwrap().answer;
    assert_eq!(word.len(), 5);
    let wrong = if word == "pilot" { "stone" } else { "pilot" };

    // A word that is none, a short one, a backspace, then six wrong guesses.
    let mut script = format!(
        "{PRACTICE_ROW}{}{}",
        typed("qqqqq"),
        "typed 14 -\n".repeat(5)
    );
    script += &typed("pil");
    script += &"typed 14 -\n".repeat(3);
    script += &typed(wrong).repeat(6);
    script += "key home\n";
    assert_eq!(run(d.path(), fresh(d.path()), &script), 0);
    let s = saved(d.path());
    let g = s.practice.clone().unwrap();
    assert_eq!(
        (g.answer.as_str(), g.state(), g.guesses.len()),
        (word.as_str(), State::Lost, 6)
    );
    assert_eq!(
        (
            s.practice_stats.played,
            s.practice_stats.won,
            s.practice_stats.streak
        ),
        (1, 0, 0)
    );

    // "Next word" under the finished round (the right button), solved at once.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            &format!("{PRACTICE_ROW}tap 600 1143\nkey home\n")
        ),
        0
    );
    let next = saved(d.path()).practice.unwrap();
    assert!(next.answer != word && next.guesses.is_empty());
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            &format!("{PRACTICE_ROW}{}key home\n", typed(&next.answer))
        ),
        0
    );
    let s = saved(d.path());
    assert_eq!(
        (
            s.practice_stats.played,
            s.practice_stats.won,
            s.practice_stats.dist[0]
        ),
        (2, 1, 1)
    );
}

#[test]
fn length_and_hard_mode_are_set_on_the_start_screen() {
    let d = tempfile::tempdir().unwrap();
    // "7" in the length picker, the hard mode row, then Practice.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            &format!("tap 747 360\ntap 400 455\n{PRACTICE_ROW}key home\n")
        ),
        0
    );
    let s = saved(d.path());
    assert_eq!(
        (s.length, s.hard, s.practice.as_ref().map(|g| g.len())),
        (7, true, Some(7))
    );

    // In hard mode a guess that drops a found letter is not taken.
    let mut app = demo::scene(&env_for(d.path()), "hard");
    app.entry.clear();
    assert_eq!(
        run(d.path(), app, &format!("{}key home\n", typed("chose"))),
        0
    );
    // (The scene keeps its round in memory only: nothing of it was saved.)
    assert_eq!(saved(d.path()).practice.map(|g| g.len()), Some(7));
}

#[test]
fn without_a_clock_there_is_no_word_of_the_day() {
    let d = tempfile::tempdir().unwrap();
    let mut app = fresh(d.path());
    app.fix_day(None);
    assert_eq!(
        run(
            d.path(),
            app,
            &format!("{DAILY_ROW}{}key home\n", taps("stone"))
        ),
        0
    );
    assert_eq!(saved(d.path()).daily, None);
}

#[test]
fn the_sim_clock_gives_a_day() {
    let d = tempfile::tempdir().unwrap();
    // No fixed day: the day is read from the platform's clock (the sim's is in December 2026).
    let app = WordApp::new(&env_for(d.path()), Rng::seeded(5));
    assert_eq!(
        run(d.path(), app, &format!("wait 1000\n{DAILY_ROW}key home\n")),
        0
    );
    let g = saved(d.path()).daily.unwrap();
    let day = g.day.unwrap();
    assert!((20_780..20_820).contains(&day), "{day}");
    assert_eq!(g.answer, words::daily(day));
}

#[test]
fn the_meaning_comes_from_an_installed_dictionary() {
    let d = tempfile::tempdir().unwrap();
    let env = env_for(d.path());
    let app = demo::scene(&env, "meaning");
    assert_eq!(
        app.meaning.as_ref().map(|m| m.source.as_str()),
        Some("WordNet 3.0")
    );
    assert!(app
        .meaning
        .as_ref()
        .unwrap()
        .text
        .starts_with("n 1: lifts and moves heavy objects"));
    assert_eq!(run(d.path(), app, "wait 500\nkey back\n"), 0);
    assert!(
        demo::scene(&env_for(tempfile::tempdir().unwrap().path()), "won")
            .meaning
            .is_none()
    );
}

#[test]
fn every_scene_draws() {
    for s in [
        "home",
        "home-played",
        "noclock",
        "play",
        "typing",
        "unknown",
        "hard",
        "won",
        "meaning",
        "lost",
        "six",
        "stats",
        "stats-empty",
        "help",
    ] {
        let d = tempfile::tempdir().unwrap();
        let app = demo::scene(&env_for(d.path()), s);
        // The keyboard's put-away key, the button that brings it back, the statistics tab.
        assert_eq!(
            run(
                d.path(),
                app,
                "wait 1500\ntap 170 1156\ntap 400 1130\ntap 600 164\nkey back\nkey back\n"
            ),
            0,
            "{s}"
        );
    }
}
