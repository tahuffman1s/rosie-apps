//! The engine on the game's own data, which is not in this repository. Name your copy to run
//! these: `INKCADET_TEST_DAT=/path/to/PINBALL.DAT cargo test -p rosie-inkcadet`. Without it
//! they say so and pass.

use std::path::PathBuf;

use inkcadet::data;
use inkcadet::dots::{self, luma};
use inkcadet::engine::{Engine, Input, Score};

/// The engine is one for the process: a test at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn start() -> Option<Engine> {
    let Some(path) = std::env::var_os("INKCADET_TEST_DAT").map(PathBuf::from) else {
        eprintln!("skipped: INKCADET_TEST_DAT names no data file");
        return None;
    };
    let table = data::table(&path).expect("INKCADET_TEST_DAT is a whole data file");
    Some(Engine::start(&table, 1).expect("the engine takes the table"))
}

fn grey(e: &Engine) -> Vec<u8> {
    e.screen().0.iter().map(|c| luma(*c)).collect()
}

#[test]
fn a_ball_is_played() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut e) = start() else { return };
    let l = e.layout();
    let (_, across) = e.screen();
    assert!(l.table > 200 && l.table < across);
    assert!(l.boxes.iter().all(|b| b.x >= l.table && b.w > 0));
    e.new_game(1);
    assert!(e.state().playing);
    let first = grey(&e);
    let (mut kept, mut whole) = (vec![0; dots::W * dots::H], vec![0; dots::W * dots::H]);
    // Up to twenty minutes of play, the plunger and the flippers worked blindly.
    for t in 0..60 * 1200u32 {
        match t % 127 {
            0 => e.input(Input::Plunger, true),
            60 => e.input(Input::Plunger, false),
            _ => {}
        }
        if t % 40 == 0 {
            e.input(Input::Left, t % 80 == 0);
            e.input(Input::Right, t % 80 == 0);
        }
        e.run(2);
        assert!(!e.state().broken);
        // What the engine says it drew is all that changed.
        let drawn = e.drawn();
        let (screen, stride) = e.screen();
        dots::table(screen, stride, l.table, &drawn, &mut kept);
        dots::table(screen, stride, l.table, &dots::ALL, &mut whole);
        assert!(kept == whole, "look {t}");
        if e.new_score().is_some() {
            break;
        }
    }
    eprintln!("{:?} {:?} {:?}", e.state(), e.scores(), e.text(1));
    assert_ne!(grey(&e), first);
}

#[test]
fn the_plunger_goes_where_it_is_pulled() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut e) = start() else { return };
    e.new_game(1);
    // The ball is on the plunger.
    e.run(600);
    for part in [0.25, 1.0, 0.5] {
        e.pull(part);
        e.run(120);
        assert!((e.pulled() - part).abs() < 0.001, "it stays there");
    }
    // Eased back it launches nothing.
    e.pull(0.0);
    e.input(Input::Plunger, false);
    e.run(12);
    assert_eq!(e.pulled(), 0.0);
    e.pull(1.0);
    e.input(Input::Plunger, false);
    e.run(12);
    assert_eq!(e.pulled(), 0.0);
}

#[test]
fn pause_scores_demo_and_a_second_start() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..2 {
        let Some(mut e) = start() else { return };
        let list = vec![
            Score {
                name: "Ada".into(),
                score: 70,
            },
            Score {
                name: "Bo".into(),
                score: 5,
            },
        ];
        e.set_scores(&list);
        assert_eq!(e.scores(), list);
        e.new_game(2);
        e.run(60);
        e.pause();
        assert!(e.state().paused);
        assert!(e.text(0).contains("Resume"), "{}", e.text(0));
        let still = grey(&e);
        e.run(60);
        assert_eq!(grey(&e), still);
        e.pause();
        e.demo();
        assert!(e.state().demo);
        for _ in 0..600 {
            e.run(2);
        }
        e.demo();
        assert!(!e.state().broken);
    }
}
