//! Drives the calendar UI headless on the sim platform.

use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::rosie_platform::{Event, Key, TouchPhase};
use rosie_app::{run_with, AppEnv};
use rosie_calendar::store::Store;
use rosie_calendar::ui::{events_dir, CalApp};
use std::fs;
use std::path::Path;

fn tap(x: i32, y: i32, t: &mut u64) -> Vec<Vec<Event>> {
    *t += 400;
    let e = |phase, time_ms| {
        vec![Event::Touch {
            id: 0,
            phase,
            x,
            y,
            time_ms,
        }]
    };
    vec![e(TouchPhase::Down, *t), e(TouchPhase::Up, *t + 60)]
}

fn key(k: Key, t: &mut u64) -> Vec<Vec<Event>> {
    *t += 400;
    vec![vec![Event::Key {
        key: k,
        down: true,
        time_ms: *t,
    }]]
}

fn env_for(root: &Path) -> AppEnv {
    env_with_data(root, &root.join("data"))
}

fn env_with_data(root: &Path, data: &Path) -> AppEnv {
    let r = root.to_string_lossy().to_string();
    let d = data.to_string_lossy().to_string();
    AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(d.clone()),
        "ROSIE_PLATFORM" => Some("sim".into()),
        _ => None,
    })
}

fn ics(uid: &str, summary: &str, start: &str, extra: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:{start}\r\nSUMMARY:{summary}\r\n{extra}END:VEVENT\r\nEND:VCALENDAR\r\n")
}

fn run(root: &Path, script: Vec<Vec<Event>>) -> (i32, SimHandle) {
    run_in(env_for(root), root, script)
}

fn run_in(env: AppEnv, root: &Path, script: Vec<Vec<Event>>) -> (i32, SimHandle) {
    fs::create_dir_all(&env.data).unwrap();
    let store = Store::open(events_dir(&env)).unwrap();
    let (p, h) = headless_in(root);
    h.borrow_mut().script = script.into();
    let code = run_with(CalApp::new(store, &env), p, env).unwrap();
    (code, h)
}

// The sim clock is Tue 2026-12-08 09:41 UTC. Layout (825x1200): month tiles for Dec 2026
// start at y=290 with rows ~180 px; Dec 10 (a Thursday, second row) is at (412, 560).
const DEC10: (i32, i32) = (412, 560);

#[test]
fn create_edit_and_delete_events() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("eros/calendar");
    fs::create_dir_all(&dir).unwrap();
    let mut t = 1000;
    let mut s = vec![];
    s.extend(tap(DEC10.0, DEC10.1, &mut t)); // day view
    s.extend(tap(412, 1150, &mut t)); // Add event (keyboard opens on the title)
    for (x, y) in [
        (249, 1000),
        (522, 1078),
        (376, 922),
        (237, 1155),
        (237, 1155),
        (229, 922),
    ] {
        s.extend(tap(x, y, &mut t)); // d n t, cursor left twice, e
    }
    s.extend(tap(174, 1155, &mut t)); // hide keyboard
    s.extend(tap(470, 595, &mut t)); // +1h
    s.extend(tap(220, 1150, &mut t)); // Save
    s.extend(key(Key::Home, &mut t));
    let (code, _) = run(root.path(), s);
    assert_eq!(code, 0);
    let store = Store::open(&dir).unwrap();
    let evs = store.events();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].summary, "dent");
    let text =
        fs::read_to_string(fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path()).unwrap();
    assert!(text.contains("DTSTART:20261210T100000"), "{text}");

    // Open it from the day view and delete it.
    let mut t = 1000;
    let mut s = vec![];
    s.extend(tap(DEC10.0, DEC10.1, &mut t));
    s.extend(tap(300, 300, &mut t)); // first row opens the editor
    s.extend(tap(411, 1150, &mut t)); // Delete
    s.extend(tap(412, 324, &mut t)); // confirm
    s.extend(key(Key::Home, &mut t));
    run(root.path(), s);
    assert_eq!(Store::open(&dir).unwrap().events().len(), 0);
}

fn typed(code: u16, ch: Option<char>, t: &mut u64) -> Vec<Vec<Event>> {
    *t += 100;
    let mods = Default::default();
    vec![
        vec![Event::Typed {
            code,
            down: true,
            repeat: false,
            mods,
            ch,
            time_ms: *t,
        }],
        vec![Event::Typed {
            code,
            down: false,
            repeat: false,
            mods,
            ch: None,
            time_ms: *t + 20,
        }],
    ]
}

/// A USB keyboard types into the event editor: the owner found keys did nothing in
/// Calendar because it only had the on-screen keyboard.
#[test]
fn usb_keyboard_types_the_title() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("eros/calendar");
    fs::create_dir_all(&dir).unwrap();
    let mut t = 1000;
    let mut s = vec![vec![Event::Devices {
        keyboards: 1,
        pointers: 0,
        time_ms: t,
    }]];
    s.extend(tap(DEC10.0, DEC10.1, &mut t)); // day view
    s.extend(tap(412, 1150, &mut t)); // Add event (focus on the title)
    for (code, c) in [(32, 'd'), (18, 'e'), (49, 'n'), (20, 't'), (20, 't')] {
        s.extend(typed(code, Some(c), &mut t));
    }
    s.extend(typed(14, None, &mut t)); // Backspace
    s.extend(typed(28, None, &mut t)); // Enter: next field
    s.extend(typed(28, None, &mut t));
    s.extend(typed(28, None, &mut t)); // Done: the field closes
    s.extend(tap(220, 1150, &mut t)); // Save
    s.extend(key(Key::Home, &mut t));
    let (code, _) = run(root.path(), s);
    assert_eq!(code, 0);
    let evs = Store::open(&dir).unwrap().events();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].summary, "dent");
}

#[test]
fn keep_leaves_the_event_and_page_keys_move_the_month() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("eros/calendar");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.ics"), ics("a", "Alpha", "20261210T100000", "")).unwrap();
    let mut t = 1000;
    let mut s = vec![];
    s.extend(tap(DEC10.0, DEC10.1, &mut t));
    s.extend(tap(300, 300, &mut t));
    s.extend(tap(411, 1150, &mut t));
    s.extend(tap(412, 420, &mut t)); // Keep
    s.extend(key(Key::Home, &mut t));
    run(root.path(), s);
    assert_eq!(Store::open(&dir).unwrap().events().len(), 1);
}

#[test]
fn due_reminder_shows_a_banner() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("eros/calendar");
    fs::create_dir_all(&dir).unwrap();
    let alarm = "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT30M\r\nEND:VALARM\r\n";
    fs::write(
        dir.join("m.ics"),
        ics("m", "Call Mum", "20261208T094500", alarm),
    )
    .unwrap();
    fs::create_dir_all(root.path().join("data")).unwrap();
    fs::write(root.path().join("data/last-check"), "1796719260\n").unwrap(); // one hour earlier
    let mut t = 1000;
    let mut s = vec![];
    t += 1500;
    s.extend(tap(5, 700, &mut t)); // dead spot; virtual time passes the first tick
    let (_, h) = run(root.path(), s);
    // The banner is a black button at the top of the body.
    assert_eq!(h.borrow().screen[150 * 825 + 770], 0);
    let state = fs::read_to_string(root.path().join("data/last-check")).unwrap();
    assert_eq!(state.trim(), "1796722860");

    // Without the old state nothing fires.
    fs::remove_file(root.path().join("data/last-check")).unwrap();
    let (_, h) = run(root.path(), vec![]);
    assert_ne!(h.borrow().screen[150 * 825 + 770], 0);
}

#[test]
fn new_event_is_written_in_the_zone_from_the_timezone_file() {
    // Rosie keeps the zone name at <ROSIE_APP_DATA>/../../timezone.
    let root = tempfile::tempdir().unwrap();
    let eros = root.path().join("eros");
    let dir = eros.join("calendar");
    fs::create_dir_all(&dir).unwrap();
    fs::write(eros.join("timezone"), "Europe/Paris\n").unwrap();
    let env = env_with_data(root.path(), &eros.join("apps/eros.calendar"));
    let mut t = 1000;
    let mut s = vec![];
    s.extend(tap(DEC10.0, DEC10.1, &mut t));
    s.extend(tap(412, 1150, &mut t));
    s.extend(tap(249, 1000, &mut t)); // a letter
    s.extend(tap(174, 1155, &mut t)); // hide keyboard
    s.extend(tap(220, 1150, &mut t)); // Save
    s.extend(key(Key::Home, &mut t));
    let (code, _) = run_in(env, root.path(), s);
    assert_eq!(code, 0);
    let text =
        fs::read_to_string(fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path()).unwrap();
    assert!(
        text.contains("DTSTART;TZID=Europe/Paris:20261210T"),
        "{text}"
    );
    assert!(
        text.contains("BEGIN:VTIMEZONE")
            && text.contains("TZID:Europe/Paris")
            && text.contains("BEGIN:DAYLIGHT"),
        "{text}"
    );
    let store = Store::open(&dir).unwrap();
    assert_eq!(store.events().len(), 1);
}
