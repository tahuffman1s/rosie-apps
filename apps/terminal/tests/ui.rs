use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::rosie_platform::{Event, Key, TouchPhase};
use rosie_app::{run_with, AppEnv};
use rosie_terminal::app::TerminalApp;

fn tap(x: i32, y: i32, t: u64) -> Vec<Vec<Event>> {
    let e = |phase, time_ms| {
        vec![Event::Touch {
            id: 0,
            phase,
            x,
            y,
            time_ms,
        }]
    };
    vec![e(TouchPhase::Down, t), e(TouchPhase::Up, t + 50)]
}

fn run(script: Vec<Vec<Event>>, cmd: &str) -> (i32, rosie_app::rosie_platform::sim::SimHandle) {
    let root = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(root.path());
    h.borrow_mut().script = script.into();
    let app = TerminalApp::new(
        (825, 1200),
        Some(vec!["/bin/sh".into(), "-c".into(), cmd.into()]),
    );
    let code = run_with(app, p, AppEnv::from_lookup(|_| None)).unwrap();
    (code, h)
}

#[test]
fn keyboard_taps_reach_the_shell() {
    let out = tempfile::tempdir().unwrap();
    let f = out.path().join("got");
    // Type "hi" + Enter on the on-screen keyboard (h, i, Enter); head writes it and exits.
    let mut s = Vec::new();
    s.extend(tap(501, 1000, 1000));
    s.extend(tap(612, 922, 1300));
    s.extend(tap(750, 1156, 1600));
    let (code, h) = run(s, &format!("exec head -n1 > {}", f.display()));
    assert_eq!(code, 0);
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "hi\n");
    assert!(!h.borrow().refreshes.is_empty());
}

#[test]
fn home_exits_and_close_exits() {
    let (code, _) = run(
        vec![vec![Event::Key {
            key: Key::Home,
            down: true,
            time_ms: 100,
        }]],
        "exec cat",
    );
    assert_eq!(code, 0);
    let (code, _) = run(tap(60, 76, 100), "exec cat");
    assert_eq!(code, 0);
}

#[test]
fn grid_follows_font_and_keyboard() {
    let app = TerminalApp::new(
        (825, 1200),
        Some(vec!["/bin/sh".into(), "-c".into(), "exec cat".into()]),
    );
    let (c, r) = app.grid();
    assert!(c >= 60 && (15..=30).contains(&r), "{c}x{r}");
}
