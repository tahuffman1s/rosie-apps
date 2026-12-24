use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::rosie_platform::{Event, Key, TouchPhase};
use rosie_app::{run_with, AppEnv};
use rosie_notes::ui::Notes;
use std::fs;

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

fn run(root: &std::path::Path, script: Vec<Vec<Event>>) -> i32 {
    let (p, h) = headless_in(root);
    h.borrow_mut().script = script.into();
    let env = AppEnv::from_lookup(|k| match k {
        "ROSIE_SIM_ROOT" => Some(root.to_string_lossy().into()),
        "ROSIE_APP_DATA" => Some(root.join("data").to_string_lossy().into()),
        _ => None,
    });
    run_with(Notes::new(env), p, env_clone(root)).unwrap()
}

fn env_clone(root: &std::path::Path) -> AppEnv {
    AppEnv::from_lookup(|k| match k {
        "ROSIE_SIM_ROOT" => Some(root.to_string_lossy().into()),
        "ROSIE_APP_DATA" => Some(root.join("data").to_string_lossy().into()),
        _ => None,
    })
}

fn kb(c: char) -> (i32, i32) {
    // key centres of the letter rows (see the keyboard layout); only the letters used here
    let rows = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm,."];
    let ys = [844, 922, 1000, 1078];
    for (r, row) in rows.iter().enumerate() {
        if let Some(i) = row.find(c) {
            let x = match r {
                2 => 50 + i as i32 * 90 + (i as i32) / 3,
                _ => 46 + i as i32 * 81,
            };
            return (x + if r == 3 { 82 } else { 0 }, ys[r]);
        }
    }
    panic!("no key {c}")
}

#[test]
fn new_note_typed_saved_listed_and_home_exits() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = Vec::new();
    let mut add = |s: &mut Vec<Vec<Event>>, x, y| {
        s.extend(tap(x, y, t));
        t += 300;
    };
    add(&mut s, 765, 148); // + (new note, keyboard open, "# " prefilled)
    for c in "hi".chars() {
        let (x, y) = kb(c);
        add(&mut s, x, y);
    }
    add(&mut s, 60, 76); // X: save and back to the list
    s.push(vec![Event::Key {
        key: Key::Home,
        down: true,
        time_ms: t + 500,
    }]);
    assert_eq!(run(root.path(), s), 0);
    let text = fs::read_to_string(root.path().join("notes/hi.md")).unwrap();
    assert_eq!(text, "# hi");
}

#[test]
fn untouched_new_note_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let mut s = tap(765, 148, 1000);
    s.extend(tap(60, 76, 1300));
    run(root.path(), s);
    let n = fs::read_dir(root.path().join("notes")).unwrap().count();
    assert_eq!(n, 0);
}

#[test]
fn delete_asks_for_confirmation() {
    let root = tempfile::tempdir().unwrap();
    let d = root.path().join("notes");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("a.md"), "# A\nbody").unwrap();
    // open, More, Delete, then "Keep it": file stays
    let mut s = tap(300, 230, 1000);
    s.extend(tap(714, 148, 1300));
    s.extend(tap(300, 335, 1600));
    s.extend(tap(412, 433, 1900));
    run(root.path(), s);
    // screenshot-independent check of the "Keep it" path
    assert!(d.join("a.md").exists());
    // open, More, Delete, confirm: gone
    let mut s = tap(300, 230, 1000);
    s.extend(tap(714, 148, 1300));
    s.extend(tap(300, 335, 1600));
    s.extend(tap(412, 337, 1900));
    run(root.path(), s);
    assert!(!d.join("a.md").exists());
}

#[test]
fn search_finds_and_opens_a_hit() {
    let root = tempfile::tempdir().unwrap();
    let d = root.path().join("notes");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("a.md"), "# A\nthe milk is here").unwrap();
    let mut t = 1000;
    let mut s = Vec::new();
    for (x, y) in [(700, 148)].into_iter().chain("milk".chars().map(kb)) {
        s.extend(tap(x, y, t));
        t += 300;
    }
    s.extend(tap(300, 230, t)); // the hit opens the note at its line
    s.push(vec![Event::Key {
        key: Key::Home,
        down: true,
        time_ms: t + 600,
    }]);
    assert_eq!(run(root.path(), s), 0);
    assert_eq!(
        fs::read_to_string(d.join("a.md")).unwrap(),
        "# A\nthe milk is here"
    );
}

fn typed(code: u16, ch: Option<char>, shift: bool, t: u64) -> Vec<Event> {
    use rosie_app::rosie_platform::Mods;
    let mods = Mods {
        shift,
        ..Mods::default()
    };
    vec![
        Event::Typed {
            code,
            down: true,
            repeat: false,
            mods,
            ch,
            time_ms: t,
        },
        Event::Typed {
            code,
            down: false,
            repeat: false,
            mods,
            ch,
            time_ms: t + 30,
        },
    ]
}

#[test]
fn hardware_keyboard_types_into_a_new_note() {
    let root = tempfile::tempdir().unwrap();
    let mut s = vec![vec![Event::Devices {
        keyboards: 1,
        pointers: 0,
        time_ms: 900,
    }]];
    s.extend(tap(765, 148, 1000)); // + (new note, "# " prefilled)
    let mut t = 1500;
    // "Hi" with Shift, Enter, "x", Backspace, "yo"
    for (code, ch, shift) in [
        (35, 'H', true),
        (23, 'i', false),
        (28, '\0', false),
        (45, 'x', false),
        (14, '\0', false),
        (21, 'y', false),
        (24, 'o', false),
    ] {
        s.push(typed(code, (ch != '\0').then_some(ch), shift, t));
        t += 100;
    }
    s.extend(tap(60, 76, t)); // X: save and back to the list
    s.push(vec![Event::Key {
        key: Key::Home,
        down: true,
        time_ms: t + 500,
    }]);
    assert_eq!(run(root.path(), s), 0);
    let text = fs::read_to_string(root.path().join("notes/Hi.md")).unwrap();
    assert_eq!(text, "# Hi\nyo");
}
