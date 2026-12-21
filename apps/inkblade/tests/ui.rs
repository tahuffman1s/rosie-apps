//! The app driven in the sim with scripted touches and keys, and whole runs played by the bot.

use std::path::Path;
use std::time::Duration;

use inkblade::bot::Bot;
use inkblade::pad::{self, Btn, PICTURE, SW};
use inkblade::run::{self, End};
use inkblade::store::Kept;
use inkblade::world::{Run, World};
use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::rosie_platform::Waveform;
use rosie_app::rosie_ui::widget::{spacer_el, El};
use rosie_app::rosie_ui::Rect;
use rosie_app::{parse_script, run_with, AppEnv, Ctx, Flow, RosieApp};

/// The app as `main.rs` has it.
struct App(bool);

impl RosieApp for App {
    type Msg = ();
    fn view(&mut self, _cx: &Ctx) -> El<()> {
        spacer_el()
    }
    fn update(&mut self, _m: (), cx: &mut Ctx) -> Flow {
        if self.0 {
            return Flow::Stay;
        }
        self.0 = true;
        match run::run(cx) {
            End::Exit => Flow::Exit(0),
            End::ScriptEnd => Flow::Stay,
        }
    }
    fn tick(&mut self, _cx: &mut Ctx) -> Option<()> {
        (!self.0).then_some(())
    }
    fn tick_every(&self) -> Option<Duration> {
        Some(Duration::from_millis(if self.0 { 3_600_000 } else { 1 }))
    }
}

fn play(root: &Path, script: &str) -> SimHandle {
    let r = root.to_string_lossy().to_string();
    let d = root.join("data").to_string_lossy().to_string();
    let env = AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(d.clone()),
        "ROSIE_PLATFORM" => Some("sim".into()),
        _ => None,
    });
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(App(false), p, env).unwrap();
    h
}

fn kept(root: &Path) -> Kept {
    Kept::load(&root.join("data"))
}

fn tap(b: Btn) -> String {
    let r = pad::area(b, false);
    format!("tap {} {}\n", r.x + r.w as i32 / 2, r.y + r.h as i32 / 2)
}

const PLAY: &str = "wait 300\ntap 400 780\n";

#[test]
fn everything_on_the_screen_is_black_or_white() {
    let d = tempfile::tempdir().unwrap();
    let h = play(
        d.path(),
        &format!("{PLAY}wait 2500\n{}wait 200\n", tap(Btn::Slash)),
    );
    assert!(h.borrow().screen.iter().all(|p| *p == 0 || *p == 255));
    assert_eq!(kept(d.path()).run.unwrap().floor, 1);
}

#[test]
fn while_playing_only_quick_updates_of_what_moved_go_out() {
    let d = tempfile::tempdir().unwrap();
    let h = play(
        d.path(),
        &format!("{PLAY}wait 2500\nlong 212 740\nwait 300\n"),
    );
    let h = h.borrow();
    // From the whole screen that began the floor on.
    let whole = Rect::new(0, 0, SW as u32, 1200);
    let from = h.refreshes.iter().rposition(|r| r.rect == whole).unwrap();
    let game = &h.refreshes[from + 1..];
    assert!(game.len() > 40, "{} updates", game.len());
    let mut area = 0u64;
    for r in game {
        assert!(matches!(r.waveform, Waveform::Fast | Waveform::A2 | Waveform::Du) && !r.full);
        area += r.rect.w as u64 * r.rect.h as u64;
    }
    let mean = area / game.len() as u64;
    let picture = PICTURE.w as u64 * PICTURE.h as u64;
    assert!(mean * 10 < picture, "an update is {mean} dots on average");
}

#[test]
fn a_run_left_is_there_to_go_on_with() {
    let d = tempfile::tempdir().unwrap();
    play(d.path(), &format!("{PLAY}wait 900\nkey home\n"));
    let mut k = kept(d.path());
    let run = k.run.as_mut().expect("kept");
    run.floor = 6;
    run.score = 777;
    k.save(&d.path().join("data"));
    // GO ON is on the left; it goes on with that floor, not with a new run.
    let h = play(
        d.path(),
        "wait 300\ntap 200 780\nwait 700\nkey power\nwait 300\nkey home\n",
    );
    assert_eq!(h.borrow().power_log, ["suspend"]);
    let run = kept(d.path()).run.unwrap();
    assert_eq!((run.floor, run.score), (6, 777));
}

#[test]
fn standing_still_ends_the_run_and_again_begins_another() {
    let d = tempfile::tempdir().unwrap();
    // (A finger on nothing, so that the game does not pause by itself.)
    let idle = "wait 3000\ntap 420 1190\n".repeat(40);
    play(d.path(), &format!("{PLAY}{idle}"));
    let k = kept(d.path());
    assert_eq!((k.run, k.best_floor, k.runs), (None, 1, 1));
    play(d.path(), &format!("{PLAY}{idle}tap 400 880\nwait 200\n"));
    let k = kept(d.path());
    assert_eq!((k.run.map(|r| r.floor), k.runs), (Some(1), 3));
}

#[test]
fn left_alone_the_game_pauses_itself() {
    let d = tempfile::tempdir().unwrap();
    let h = play(
        d.path(),
        &format!("{PLAY}wait 500\n{}", "wait 2000\n".repeat(30)),
    );
    // Either way (it paused, or the run was over first) the panel is let rest.
    assert!(!h.borrow().game);
}

#[test]
fn the_settings_are_kept() {
    let d = tempfile::tempdir().unwrap();
    play(
        d.path(),
        "wait 300\ntap 200 910\ntap 600 910\ntap 200 1020\nkey home\n",
    );
    let k = kept(d.path());
    assert_eq!((k.pace, k.steady, k.left_handed), (2, true, true));
}

#[test]
fn whole_runs_can_be_played_and_never_get_stuck() {
    for seed in 0..12 {
        let mut w = World::new(Run::new(seed), 0.92);
        let mut bot = Bot::new(seed, 700);
        while !w.over() && w.run.floor < 16 {
            let want = bot.want(&w);
            w.step(&want);
            assert!(
                w.time < 240.0,
                "run {seed} is stuck on floor {}",
                w.run.floor
            );
            if w.left() {
                w = w.next();
            }
        }
        assert!(
            w.run.floor >= 5,
            "run {seed} ended on floor {}",
            w.run.floor
        );
    }
}
