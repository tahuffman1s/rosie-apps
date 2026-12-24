//! Demo scenes with fixed words and a fixed day: screenshots in the sim and UI tests.
//!
//! Scenes: home, home-played, noclock, play, typing, unknown, hard, won, meaning, lost, six,
//! stats, stats-empty, help.

use std::path::Path;

use rosie_app::AppEnv;

use super::{Mode, Screen, WordApp};
use crate::game::Game;
use crate::store::Save;
use crate::words::Rng;

/// The day of the scenes: 2026-12-12.
pub const DAY: i64 = 20_799;

fn played(answer: &str, guesses: &[&str], day: Option<i64>) -> Game {
    let mut g = Game::new(answer, day);
    g.guesses = guesses.iter().map(|w| w.to_string()).collect();
    g
}

/// A past of rounds, for the statistics.
fn history(save: &mut Save) {
    // Ten days, one of them (four days ago) without finding the word.
    for (i, n) in [
        (0, 4),
        (1, 3),
        (2, 5),
        (3, 4),
        (4, 2),
        (5, 4),
        (6, 0),
        (7, 6),
        (8, 3),
        (9, 4),
    ] {
        let mut g = Game::new("crane", Some(DAY - 10 + i));
        if n == 0 {
            g.guesses = vec!["pilot".to_string(); 6];
        } else {
            g.guesses = vec!["pilot".to_string(); n - 1];
            g.guesses.push("crane".into());
        }
        save.daily_stats.record(&g);
    }
    for n in [3, 4, 4, 5, 2, 4, 6, 3] {
        let mut g = Game::new("crane", None);
        g.guesses = vec!["pilot".to_string(); n - 1];
        g.guesses.push("crane".into());
        save.practice_stats.record(&g);
    }
}

/// A one-word StarDict dictionary named like WordNet, so that a scene shows a meaning.
pub fn plant_dictionary(books: &Path, word: &str, text: &str) {
    let dir = books.join("dictionaries/wordnet");
    let _ = std::fs::create_dir_all(&dir);
    let mut idx = word.as_bytes().to_vec();
    idx.push(0);
    idx.extend(0u32.to_be_bytes());
    idx.extend((text.len() as u32).to_be_bytes());
    let ifo = format!("StarDict's dict ifo file\nversion=2.4.2\nbookname=WordNet 3.0\nwordcount=1\nidxfilesize={}\nsametypesequence=m\n", idx.len());
    let _ = std::fs::write(dir.join("wordnet.ifo"), ifo);
    let _ = std::fs::write(dir.join("wordnet.idx"), idx);
    let _ = std::fs::write(dir.join("wordnet.dict"), text);
}

pub fn scene(env: &AppEnv, name: &str) -> WordApp {
    let mut app = WordApp::new(env, Rng::seeded(11));
    app.save = Save::default();
    app.fix_day(Some(DAY));
    let show = |app: &mut WordApp, mode: Mode| {
        app.mode = mode;
        app.screen = Screen::Game;
        app.look_up();
    };
    match name {
        "home" => {}
        "home-played" => {
            history(&mut app.save);
            app.save.daily = Some(played("crane", &["stone", "brake", "crane"], Some(DAY)));
            app.save.practice = Some(played("planet", &["garden", "pliant"], None));
            app.save.length = 6;
            app.save.hard = true;
        }
        "noclock" => app.fix_day(None),
        "play" | "typing" | "unknown" => {
            app.save.daily = Some(played("crane", &["stone", "brake"], Some(DAY)));
            show(&mut app, Mode::Daily);
            if name != "play" {
                app.entry = if name == "typing" {
                    "cra".into()
                } else {
                    "crnae".into()
                };
            }
            if name == "unknown" {
                app.note = Some(crate::game::Reject::Unknown.text());
            }
        }
        "hard" => {
            app.save.hard = true;
            app.save.practice = Some(played("crane", &["cable"], None));
            show(&mut app, Mode::Practice);
            app.entry = "chose".into();
            app.note = Some(crate::game::Reject::MustUse('a').text());
        }
        "won" | "meaning" => {
            history(&mut app.save);
            let g = played("crane", &["stone", "brake", "crane"], Some(DAY));
            app.save.daily_stats.record(&g);
            app.save.daily = Some(g);
            if name == "meaning" {
                plant_dictionary(&env.books, "crane", "crane\nn 1: lifts and moves heavy objects; lifting tackle is suspended from a pivoted boom that rotates around a vertical axis\n2: large long-necked wading bird of marshes and plains in many parts of the world\nv 1: stretch (the neck) so as to see better");
            }
            show(&mut app, Mode::Daily);
        }
        "lost" => {
            app.save.practice = Some(played(
                "crane",
                &["stone", "brake", "grape", "frame", "trade", "crate"],
                None,
            ));
            show(&mut app, Mode::Practice);
        }
        "six" => {
            app.save.length = 6;
            app.save.practice = Some(played("planet", &["garden", "pliant"], None));
            show(&mut app, Mode::Practice);
            app.entry = "plan".into();
        }
        "stats" | "stats-empty" => {
            if name == "stats" {
                history(&mut app.save);
            }
            app.screen = Screen::Stats;
        }
        "help" => app.screen = Screen::Help,
        _ => {}
    }
    app
}
