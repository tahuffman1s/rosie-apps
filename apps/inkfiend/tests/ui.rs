//! The app driven in the sim with scripted touches and keys.
//!
//! The engine lives in globals and starts once per process, so only one test here starts
//! it: `a_game_plays_and_its_picture_is_dots`, which needs a WAD (none comes with the app):
//! set `INKFIEND_TEST_WAD` to one (Freedoom's `freedoom1.wad` does). Without it, it does
//! nothing.

use std::path::Path;
use std::time::Duration;

use inkfiend::pad::{self, Btn, PICTURE};
use inkfiend::run::{self, End};
use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::rosie_ui::widget::{spacer_el, El};
use rosie_app::{parse_script, run_with, AppEnv, Ctx, Flow, RosieApp};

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

fn run(root: &Path, script: &str) -> (i32, SimHandle) {
    std::fs::create_dir_all(root.join("books")).unwrap();
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    let env = env_for(root);
    let code = run_with(App(false), p, env).unwrap();
    (code, h)
}

fn tap(b: Btn) -> String {
    let r = pad::area(b);
    format!(
        "tap {} {}\nwait 300\n",
        r.x + r.w as i32 / 2,
        r.y + r.h as i32 / 2
    )
}

fn hold(b: Btn) -> String {
    let r = pad::area(b);
    format!("long {} {}\n", r.x + r.w as i32 / 2, r.y + r.h as i32 / 2)
}

#[test]
fn with_no_games_the_list_says_where_to_put_them_and_home_closes() {
    let d = tempfile::tempdir().unwrap();
    let (code, h) = run(d.path(), "wait 500\nkey home\n");
    assert_eq!(code, 0);
    // Black and white only, and something written.
    let s = &h.borrow().screen;
    assert!(s.iter().all(|p| *p == 0 || *p == 255));
    assert!(s.iter().filter(|p| **p == 0).count() > 10_000);
}

#[test]
fn a_game_plays_and_its_picture_is_dots() {
    let Some(wad) = std::env::var_os("INKFIEND_TEST_WAD") else {
        return;
    };
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("books/Games")).unwrap();
    std::fs::copy(&wad, d.path().join("books/Games/test.wad")).unwrap();
    // The first game on the list, its menu, a new game, then walking.
    let script = format!(
        "wait 500\ntap 400 300\nwait 3000\n{}{}{}{}wait 2000\n{}{}{}wait 600\n",
        tap(Btn::Menu),
        tap(Btn::Enter),
        tap(Btn::Enter),
        tap(Btn::Enter),
        hold(Btn::Forward),
        hold(Btn::Forward),
        hold(Btn::TurnRight)
    );
    let (_, h) = run(d.path(), &script);
    let s = &h.borrow().screen;
    let w = 825usize;
    let picture: Vec<u8> = (PICTURE.y..PICTURE.bottom())
        .flat_map(|y| (PICTURE.x..PICTURE.right()).map(move |x| (y as usize, x as usize)))
        .map(|(y, x)| s[y * w + x])
        .collect();
    assert!(
        picture.iter().all(|p| *p == 0 || *p == 255),
        "the picture is black and white dots"
    );
    let black = picture.iter().filter(|p| **p == 0).count() as f32 / picture.len() as f32;
    assert!(
        (0.15..0.85).contains(&black),
        "a picture, not a blank: {black}"
    );
    // The game's own folder, with its saves' folder.
    assert!(d.path().join("data/games/TEST/.savegame").is_dir());
}
