//! Drives the app headless on the sim platform with scripted touches and keys, then looks at
//! what it saved. Coordinates are those of the 825x1200 screen (docs/screenshots/inkblot-*.png).

use std::path::Path;

use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_inkblot::blot;
use rosie_inkblot::grid::{Board, Mark, Picture};
use rosie_inkblot::puzzles;
use rosie_inkblot::solve::next_step;
use rosie_inkblot::store::Save;
use rosie_inkblot::ui::demo::{self, DAY};
use rosie_inkblot::ui::InkApp;

const PICTURES: &str = "tap 300 170\n";
const DAILY: &str = "tap 300 265\n";
const BLOTS: &str = "tap 300 360\n";
const UNDO: &str = "tap 200 1143\n";
const HINT: &str = "tap 600 1143\n";
const CROSS: &str = "tap 600 1067\n";
/// The right button under a solved puzzle.
const NEXT: &str = "tap 600 1143\n";
const HOME: &str = "key home\n";

fn env_for(root: &Path) -> AppEnv {
    let r = root.to_string_lossy().to_string();
    AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(format!("{r}/data")),
        "ROSIE_PLATFORM" => Some("sim".into()),
        "ROSIE_BOOKS" => Some(format!("{r}/books")),
        _ => None,
    })
}

fn run_app(root: &Path, app: InkApp, script: &str) {
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    assert_eq!(run_with(app, p, env_for(root)).unwrap(), 0);
}

/// Start the app on the day of the demo scenes, play `script`, and read what was saved.
fn play(root: &Path, script: &str) -> Save {
    let mut app = InkApp::new(&env_for(root));
    app.fix_day(Some(DAY));
    run_app(root, app, script);
    Save::load(&root.join("data/state.json"))
}

/// The picture `i` in the gallery.
fn tile(i: usize) -> String {
    format!("tap {} {}\n", 110 + i % 5 * 150, 181 + i / 5 * 168)
}

fn square(size: usize, x: usize, y: usize) -> String {
    let (x0, y0, cell) = if size == 5 {
        (217, 403, 104)
    } else {
        (205, 390, 58)
    };
    format!("{} {}", x0 + cell * x + cell / 2, y0 + cell * y + cell / 2)
}

/// Taps that fill every black square.
fn fill(p: &Picture) -> String {
    (0..p.black.len())
        .filter(|i| p.black[*i])
        .map(|i| format!("tap {}\n", square(p.size, i % p.size, i / p.size)))
        .collect()
}

#[test]
fn a_picture_is_found_and_the_next_one_opened() {
    let d = tempfile::tempdir().unwrap();
    let all = puzzles::all();
    // The second picture is opened with the button under the first and begun.
    let s = play(
        d.path(),
        &format!(
            "{PICTURES}{}{}{NEXT}tap {}\n{HOME}",
            tile(0),
            fill(&all[0].1),
            square(5, 2, 0)
        ),
    );
    assert!(s.pictures[all[0].0].solved);
    assert_eq!(
        (
            s.pictures[all[1].0].solved,
            s.pictures[all[1].0].marks.as_str()
        ),
        (false, "..#......................")
    );
    // A solved board takes no more taps; coming back to the other goes on where it was.
    let s = play(
        d.path(),
        &format!(
            "{PICTURES}{}tap {}\nkey back\n{}tap {}\n{HOME}",
            tile(0),
            square(5, 0, 0),
            tile(1),
            square(5, 2, 1)
        ),
    );
    assert!(s.pictures[all[0].0].solved && s.pictures_solved() == 1);
    assert_eq!(s.pictures[all[1].0].marks, "..#....#.................");
}

#[test]
fn a_large_picture_is_found_by_touch() {
    let d = tempfile::tempdir().unwrap();
    let i = puzzles::all()
        .iter()
        .position(|(n, _)| *n == "A cat")
        .unwrap();
    let s = play(
        d.path(),
        &format!("{PICTURES}{}{}{HOME}", tile(i), fill(&puzzles::all()[i].1)),
    );
    assert!(s.pictures["A cat"].solved);
}

#[test]
fn squares_are_filled_crossed_wiped_and_undone() {
    let d = tempfile::tempdir().unwrap();
    let at = |x| square(5, x, 0);
    let open = format!("{PICTURES}{}", tile(0));
    let marks = |script: String| play(d.path(), &script).pictures["A heart"].marks[..5].to_string();
    // Tap fills, hold crosses out, a second tap wipes.
    assert_eq!(
        marks(format!(
            "{open}tap {}\nlong {}\ntap {}\ntap {}\n{HOME}",
            at(0),
            at(1),
            at(2),
            at(2)
        )),
        "#x..."
    );
    // The other tool, by its button and back by a page key; holding turns a mark over.
    assert_eq!(
        marks(format!(
            "{open}{CROSS}tap {}\nkey pageforward\ntap {}\nlong {}\n{HOME}",
            at(2),
            at(3),
            at(0)
        )),
        "xxx#."
    );
    // Undo takes back one step at a time.
    assert_eq!(
        marks(format!("{open}tap {}\ntap {}\n{UNDO}{HOME}", at(0), at(4))),
        ".xx#."
    );
}

#[test]
fn tapping_a_met_clue_crosses_out_the_rest_and_an_open_one_does_nothing() {
    let d = tempfile::tempdir().unwrap();
    // The heart's first row is 1 1: squares 2 and 4.
    let clue = "tap 180 455\n";
    let open = format!("{PICTURES}{}", tile(0));
    let one = play(
        d.path(),
        &format!("{open}tap {}\n{clue}{HOME}", square(5, 1, 0)),
    );
    assert!(one.pictures["A heart"].marks.starts_with(".#..."));
    let both = play(
        d.path(),
        &format!("{open}tap {}\n{clue}{HOME}", square(5, 3, 0)),
    );
    assert!(both.pictures["A heart"].marks.starts_with("x#x#x"));
}

#[test]
fn hints_alone_solve_a_blot_and_clear_a_mistake_first() {
    let d = tempfile::tempdir().unwrap();
    let p = blot::blot(blot::day_seed(DAY));
    let white = p.black.iter().position(|b| !b).unwrap();
    // A wrong square, then Hint twice: it is gone again.
    let s = play(
        d.path(),
        &format!(
            "{DAILY}tap {}\n{HINT}{HINT}{HOME}",
            square(10, white % 10, white / 10)
        ),
    );
    let r = s.daily.unwrap();
    assert_eq!(
        (r.day, r.solved, r.marks.contains('#')),
        (Some(DAY), false, false)
    );
    // As many hints as the puzzle takes, two presses each: one more would be "Another blot".
    let mut b = Board::new(p.size);
    let mut hints = 0;
    while !b.solves(&p) {
        let (l, black, white) = next_step(&p, &b).unwrap();
        b.put(l, black, Mark::Black);
        b.put(l, white, Mark::Cross);
        hints += 1;
    }
    let last = play(
        d.path(),
        &format!("{DAILY}{}{HOME}", HINT.repeat(2 * hints)),
    );
    assert!(last.daily.as_ref().unwrap().solved);
    assert_eq!(
        (last.dailies_solved, last.blots_solved, last.blot),
        (1, 0, None)
    );
    // Played again it counts no second time.
    let again = play(
        d.path(),
        &format!("{DAILY}tap 200 1143\n{}{HOME}", fill(&p)),
    );
    assert_eq!(
        (again.dailies_solved, again.daily.unwrap().solved),
        (1, true)
    );
}

#[test]
fn a_blot_is_kept_until_it_is_solved_and_followed_by_another() {
    let d = tempfile::tempdir().unwrap();
    let first = play(d.path(), &format!("{BLOTS}{HOME}")).blot.unwrap();
    assert_eq!(
        play(d.path(), &format!("{BLOTS}{HOME}")).blot.unwrap().seed,
        first.seed
    );
    let s = play(
        d.path(),
        &format!("{BLOTS}{}{NEXT}{HOME}", fill(&blot::blot(first.seed))),
    );
    assert_eq!(s.blots_solved, 1);
    assert!(s.blot.is_some_and(|b| b.seed != first.seed && !b.solved));
}

#[test]
fn without_a_clock_there_is_no_blot_of_the_day() {
    let d = tempfile::tempdir().unwrap();
    let mut app = InkApp::new(&env_for(d.path()));
    app.fix_day(None);
    run_app(d.path(), app, &format!("{DAILY}{HOME}"));
    assert_eq!(Save::load(&d.path().join("data/state.json")).daily, None);
}

#[test]
fn every_scene_draws() {
    for s in demo::SCENES {
        let d = tempfile::tempdir().unwrap();
        let app = demo::scene(&env_for(d.path()), s);
        run_app(
            d.path(),
            app,
            "wait 1500\ntap 400 600\ntap 600 1143\nkey back\nkey back\nkey back\n",
        );
    }
}
