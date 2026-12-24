//! Demo scenes with a fixed day: screenshots in the sim and UI tests.

use rosie_app::AppEnv;

use super::{InkApp, Screen, Which};
use crate::blot;
use crate::grid::{Board, Mark, Picture};
use crate::puzzles;
use crate::solve::next_step;
use crate::store::{BlotRound, PictureRound, Save};

/// The day of the scenes: 2026-12-21.
pub const DAY: i64 = 20_808;

pub const SCENES: [&str; 11] = [
    "home",
    "home-played",
    "noclock",
    "gallery",
    "play",
    "small",
    "hint",
    "mistake",
    "found",
    "blot",
    "help",
];

/// A board `steps` hints into the puzzle.
fn begun(p: &Picture, steps: usize) -> Board {
    let mut b = Board::new(p.size);
    for _ in 0..steps {
        if let Some((l, black, white)) = next_step(p, &b) {
            b.put(l, black, Mark::Black);
            b.put(l, white, Mark::Cross);
        }
    }
    b
}

fn solved(p: &Picture) -> String {
    p.black.iter().map(|b| if *b { '#' } else { '.' }).collect()
}

pub fn scene(env: &AppEnv, name: &str) -> InkApp {
    let mut app = InkApp::new(env);
    app.save = Save::default();
    app.fix_day(Some(DAY));
    let all = puzzles::all();
    let cat = all.iter().position(|(n, _)| *n == "A cat").unwrap_or(0);
    let put = |app: &mut InkApp, i: usize, marks: String, solved: bool| {
        app.save
            .pictures
            .insert(all[i].0.into(), PictureRound { marks, solved });
    };
    match name {
        "home-played" | "gallery" => {
            for i in (0..all.len()).filter(|i| i % 7 != 3 && *i < 22) {
                put(&mut app, i, solved(&all[i].1), true);
            }
            put(&mut app, 24, begun(&all[24].1, 9).to_text(), false);
            let seed = blot::day_seed(DAY);
            app.save.daily = Some(BlotRound {
                seed,
                day: Some(DAY),
                marks: solved(&blot::blot(seed)),
                solved: true,
            });
            app.save.dailies_solved = 12;
            app.save.blots_solved = 31;
            if name == "gallery" {
                app.screen = Screen::Gallery;
            }
        }
        "noclock" => app.fix_day(None),
        "play" | "hint" | "mistake" | "found" => {
            let p = &all[cat].1;
            let mut b = begun(p, 9);
            if name == "mistake" {
                b.marks[1] = Mark::Black;
            }
            put(
                &mut app,
                cat,
                if name == "found" {
                    solved(p)
                } else {
                    b.to_text()
                },
                name == "found",
            );
            app.open(Which::Picture(cat));
            if matches!(name, "hint" | "mistake") {
                app.hint();
            }
        }
        "small" => {
            app.open(Which::Picture(0));
        }
        "blot" => {
            let seed = blot::day_seed(DAY);
            app.save.daily = Some(BlotRound {
                seed,
                day: Some(DAY),
                marks: solved(&blot::blot(seed)),
                solved: true,
            });
            app.open(Which::Daily);
        }
        "help" => app.screen = Screen::Help,
        _ => {}
    }
    app
}
