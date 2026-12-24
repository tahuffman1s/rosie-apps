//! Drives the app headless on the sim platform with scripted touches and keys, then looks at
//! what it saved. Coordinates are those of the 825x1200 screen (docs/screenshots/calculator-*.png).

use std::path::Path;

use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_calculator::eval::Angle;
use rosie_calculator::store::Save;
use rosie_calculator::ui::CalcApp;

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

fn run(root: &Path, script: &str) -> i32 {
    let env = env_for(root);
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(CalcApp::from_env(&env), p, env).unwrap()
}

fn saved(root: &Path) -> Save {
    Save::load(&root.join("data/state.json"))
}

/// The centre of a key of the basic pad (4 by 5).
fn basic(label: &str) -> String {
    const ROWS: [[&str; 4]; 5] = [
        ["C", "<", "%", "/"],
        ["7", "8", "9", "*"],
        ["4", "5", "6", "-"],
        ["1", "2", "3", "+"],
        ["n", "0", ".", "="],
    ];
    let (r, c) = find(&ROWS, label);
    format!("{} {}", 130 + c * 188, 590 + r * 131)
}

/// The centre of a key of the scientific pad (5 by 8).
fn sci(label: &str) -> String {
    const ROWS: [[&str; 5]; 8] = [
        ["sin", "cos", "tan", "ln", "log"],
        ["asin", "acos", "atan", "exp", "10x"],
        ["sq", "sqrt", "pow", "!", "inv"],
        ["(", ")", "pi", "e", "Ans"],
        ["7", "8", "9", "C", "<"],
        ["4", "5", "6", "*", "/"],
        ["1", "2", "3", "+", "-"],
        ["n", "0", ".", "%", "="],
    ];
    let (r, c) = find(&ROWS, label);
    format!("{} {}", 110 + c * 151, 468 + r * 94)
}

fn find<const N: usize>(rows: &[[&str; N]], label: &str) -> (usize, usize) {
    for (r, row) in rows.iter().enumerate() {
        if let Some(c) = row.iter().position(|k| *k == label) {
            return (r, c);
        }
    }
    panic!("no key {label}")
}

fn taps(keys: &[&str], at: fn(&str) -> String) -> String {
    keys.iter().map(|k| format!("tap {}\n", at(k))).collect()
}

const SCIENTIFIC: &str = "tap 340 148\n";
const RADIANS: &str = "tap 730 148\n";
const HISTORY: &str = "tap 765 76\n";

#[test]
fn a_sum_on_the_basic_keys_is_kept_in_the_history() {
    let d = tempfile::tempdir().unwrap();
    let script = taps(&["1", "2", "*", "3", "=", "+", "4", "%", "="], basic) + "key home\n";
    assert_eq!(run(d.path(), &script), 0);
    let s = saved(d.path());
    let h: Vec<(&str, f64)> = s
        .calc
        .history
        .iter()
        .map(|e| (e.expr.as_str(), e.value))
        .collect();
    assert_eq!(h, [("Ans+4%", 37.44), ("12×3", 36.0)]);
    assert_eq!(
        (s.calc.ans, s.calc.done, s.scientific),
        (37.44, true, false)
    );
}

#[test]
fn a_long_press_on_backspace_clears_and_home_keeps_what_was_typed() {
    let d = tempfile::tempdir().unwrap();
    let script = taps(&["9", "8", "7", "<"], basic)
        + &format!("long {}\n", basic("<"))
        + &taps(&["5", "n", "-", "2"], basic)
        + "key home\n";
    assert_eq!(run(d.path(), &script), 0);
    let s = saved(d.path());
    assert_eq!((s.calc.text(), s.calc.history.len()), ("−5−2".into(), 0));
}

#[test]
fn scientific_keys_in_degrees_and_radians() {
    let d = tempfile::tempdir().unwrap();
    let mut script = String::from(SCIENTIFIC);
    script += &taps(
        &[
            "sin", "3", "0", ")", "+", "sqrt", "1", "6", "=", "pi", "sq", "=",
        ],
        sci,
    );
    script += RADIANS;
    script += &taps(&["cos", "pi", "="], sci);
    script += "key home\n";
    assert_eq!(run(d.path(), &script), 0);
    let s = saved(d.path());
    assert!(s.scientific);
    assert_eq!(s.calc.angle, Angle::Rad);
    let h: Vec<(&str, f64)> = s
        .calc
        .history
        .iter()
        .map(|e| (e.expr.as_str(), e.value))
        .collect();
    let pi2 = std::f64::consts::PI * std::f64::consts::PI;
    assert_eq!(h, [("cos(π", -1.0), ("π²", pi2), ("sin(30)+√(16", 4.5)]);
}

#[test]
fn a_usb_keyboard_types_sums() {
    let d = tempfile::tempdir().unwrap();
    let chars = |s: &str| {
        s.chars()
            .map(|c| format!("typed 30 {c}\n"))
            .collect::<String>()
    };
    // Esc clears what is typed, Backspace takes back a key, Enter gives the answer.
    let script = chars("99")
        + "typed 1 -\n"
        + &chars("7*66")
        + "typed 14 -\n"
        + "typed 28 -\n"
        + &chars("/2=")
        + "key home\n";
    assert_eq!(run(d.path(), &script), 0);
    let s = saved(d.path());
    let h: Vec<(&str, f64)> = s
        .calc
        .history
        .iter()
        .map(|e| (e.expr.as_str(), e.value))
        .collect();
    assert_eq!(h, [("Ans÷2", 21.0), ("7×6", 42.0)]);
}

#[test]
fn an_answer_from_the_history_goes_back_into_the_calculator() {
    let d = tempfile::tempdir().unwrap();
    // Two sums; the history (newest first); the older one (second row) is put back and used.
    let mut script = taps(&["2", "+", "2", "=", "C", "1", "0", "*", "5", "="], basic);
    script += HISTORY;
    script += "tap 300 300\n";
    script += &taps(&["*", "3", "="], basic);
    script += "key home\n";
    assert_eq!(run(d.path(), &script), 0);
    let s = saved(d.path());
    assert_eq!((s.calc.history[0].expr.as_str(), s.calc.ans), ("4×3", 12.0));
}

#[test]
fn the_history_is_cleared_after_asking() {
    let d = tempfile::tempdir().unwrap();
    let mut script = taps(&["1", "+", "1", "="], basic);
    // Clear history (bottom right), Cancel, then Clear history and Clear.
    script += HISTORY;
    script += "tap 680 1142\ntap 574 272\n";
    script += "tap 680 1142\ntap 722 272\n";
    script += "key back\nkey back\n";
    assert_eq!(run(d.path(), &script), 0);
    let s = saved(d.path());
    assert!(s.calc.history.is_empty());
    assert_eq!(s.calc.ans, 2.0, "the last answer is kept");
}
