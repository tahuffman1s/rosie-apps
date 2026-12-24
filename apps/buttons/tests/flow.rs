use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::rosie_platform::{Event, Key, TouchPhase};
use rosie_app::{run_with, AppEnv};
use rosie_buttons::app::Buttons;
use rosie_buttons::{load, Action, Context, LogicalKey, Output, PressKind};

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

fn key(k: Key, t: u64) -> Vec<Vec<Event>> {
    vec![vec![Event::Key {
        key: k,
        down: true,
        time_ms: t,
    }]]
}

fn run(script: Vec<Vec<Event>>, path: &std::path::Path) -> i32 {
    let root = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(root.path());
    h.borrow_mut().script = script.into();
    run_with(
        Buttons::new(path.to_path_buf()),
        p,
        AppEnv::from_lookup(|_| None),
    )
    .unwrap()
}

#[test]
fn edit_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("eros/keymap.toml");
    let mut s = Vec::new();
    s.extend(tap(400, 340, 1000)); // Page forward
    s.extend(tap(400, 340, 1300)); // Long press
    s.extend(tap(400, 379, 1600)); // Next chapter
    s.extend(tap(60, 76, 1900)); // back to the list
    s.extend(tap(604, 1035, 2200)); // Save
    s.extend(key(Key::Home, 2500));
    assert_eq!(run(s, &path), 0);
    let km = load(&path).keymap;
    assert_eq!(
        km.action(Context::Reader, LogicalKey::PageForward, PressKind::Long),
        Action::NextChapter
    );
    assert_eq!(
        km.action(Context::Ui, LogicalKey::PageForward, PressKind::Long),
        Action::None
    );
}

#[test]
fn home_with_unsaved_changes_asks_then_discards() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keymap.toml");
    let mut s = Vec::new();
    s.extend(tap(220, 955, 1000)); // Settings
    s.extend(tap(740, 250, 1300)); // long press +
    s.extend(key(Key::Home, 1600)); // back to list
    s.extend(key(Key::Home, 1900)); // confirm screen
    s.extend(tap(400, 520, 2200)); // somewhere harmless
    s.extend(key(Key::Home, 2500)); // keeps asking
    assert_eq!(run(s, &path), 0); // script end leaves
    assert!(!path.exists());
}

#[test]
fn test_view_captures_home_and_power() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keymap.toml");
    let root = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(root.path());
    let mut s = Vec::new();
    s.extend(tap(600, 955, 1000)); // Test keys
    s.extend(key(Key::Home, 1500));
    s.extend(key(Key::Power, 1800));
    s.extend(tap(400, 655, 2200)); // Exit test
    h.borrow_mut().script = s.into();
    run_with(Buttons::new(path), p, AppEnv::from_lookup(|_| None)).unwrap();
    assert!(!h.borrow().power_log.iter().any(|l| l == "suspend"));
}

#[test]
fn code_mapping_uses_known_codes() {
    use rosie_buttons::app::code_for;
    assert_eq!(
        LogicalKey::from_code(code_for(Key::PageBack)),
        Some(LogicalKey::PageBack)
    );
    assert_eq!(
        LogicalKey::from_code(code_for(Key::Power)),
        Some(LogicalKey::Power)
    );
    assert_eq!(code_for(Key::Other(77)), 77);
}

fn key_ev(k: Key, down: bool, t: u64) -> Vec<Vec<Event>> {
    vec![vec![Event::Key {
        key: k,
        down,
        time_ms: t,
    }]]
}

/// A saved keymap with a long press on page forward and a double press on back, then
/// the test view: hold page forward (down 1000, up 1900) and double-tap back.
#[test]
fn test_view_detects_long_and_double() {
    use rosie_buttons::{serialize, Keymap};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keymap.toml");
    let mut km = Keymap::defaults();
    km.set(
        Context::Reader,
        LogicalKey::PageForward,
        PressKind::Long,
        Action::NextChapter,
    );
    km.set(
        Context::Reader,
        LogicalKey::Back,
        PressKind::Double,
        Action::RefreshScreen,
    );
    km.set_double_press_ms(300).unwrap();
    std::fs::write(&path, serialize(&km)).unwrap();

    let root = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(root.path());
    let mut s = Vec::new();
    s.extend(tap(600, 955, 1000)); // Test keys
    s.extend(key_ev(Key::PageForward, true, 3000));
    s.extend(key_ev(Key::PageForward, false, 3900));
    s.extend(key_ev(Key::Back, true, 5000));
    s.extend(key_ev(Key::Back, false, 5060));
    s.extend(key_ev(Key::Back, true, 5200));
    s.extend(key_ev(Key::Back, false, 5260));
    h.borrow_mut().script = s.into();
    let app = Buttons::new(path);
    let results = app.results.clone();
    run_with(app, p, AppEnv::from_lookup(|_| None)).unwrap();
    let got: Vec<_> = results
        .borrow()
        .iter()
        .map(|o| match o {
            Output::Press {
                key, kind, action, ..
            } => (*key, *kind, *action),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (
                LogicalKey::PageForward,
                PressKind::Long,
                Action::NextChapter
            ),
            (LogicalKey::Back, PressKind::Double, Action::RefreshScreen),
        ]
    );
    if let Ok(out) = std::env::var("BUTTONS_SHOT") {
        h.borrow().save_png(std::path::Path::new(&out)).unwrap();
    }
}
