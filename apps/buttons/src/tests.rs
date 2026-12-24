use super::*;

fn ev(code: u16, down: bool, t: u64) -> RawKey {
    RawKey {
        code,
        down,
        time_ms: t,
    }
}

fn pr(key: LogicalKey, kind: PressKind, action: Action, t: u64) -> Output {
    Output::Press {
        key,
        kind,
        action,
        time_ms: t,
    }
}

#[test]
fn defaults_roundtrip_and_stable() {
    let d = Keymap::defaults();
    let s = serialize(&d);
    let p = parse(&s).unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(p.keymap, d);
    assert_eq!(serialize(&p.keymap), s);
}

#[test]
fn edited_roundtrip() {
    let mut k = Keymap::defaults();
    k.set(
        Context::Reader,
        LogicalKey::PageForward,
        PressKind::Long,
        Action::NextChapter,
    );
    k.set(
        Context::Ui,
        LogicalKey::Power,
        PressKind::Short,
        Action::None,
    );
    k.set_double_press_ms(300).unwrap();
    k.set_long_press_ms(900).unwrap();
    assert_eq!(parse(&serialize(&k)).unwrap().keymap, k);
}

#[test]
fn sparse_file_keeps_defaults() {
    let p = parse("version = 1\n[reader]\npage_forward.long = \"next_chapter\" # hi\n").unwrap();
    assert_eq!(
        p.keymap
            .action(Context::Reader, LogicalKey::PageForward, PressKind::Long),
        Action::NextChapter
    );
    assert_eq!(
        p.keymap
            .action(Context::Reader, LogicalKey::PageForward, PressKind::Short),
        Action::NextPage
    );
    assert!(p.warnings.is_empty());
}

#[test]
fn unknowns_ignored_with_warnings() {
    let t = "version = 1\nfoo = 1\n[settings]\nwobble = 2\n[reader]\nvolume_up.short = \"sleep\"\n\
             home.triple = \"sleep\"\nhome.long = \"fly\"\nplain = \"x\"\n[extra]\na = 1\n";
    let p = parse(t).unwrap();
    assert_eq!(p.warnings.len(), 7, "{:?}", p.warnings);
    assert_eq!(
        p.keymap
            .action(Context::Reader, LogicalKey::Home, PressKind::Long),
        Action::None
    );
}

#[test]
fn friendly_errors() {
    let e = parse("[reader]\n").unwrap_err();
    assert!(e.to_string().contains("version"));
    let e = parse("version = 2\n").unwrap_err();
    assert!(e.to_string().contains("understands up to 1"));
    let e = parse("version = 1\n[reader\n").unwrap_err();
    assert_eq!(e.line, 2);
    let e = parse("version = 1\n[reader]\nhome.short = sleep\n").unwrap_err();
    assert_eq!(e.line, 3);
    let e = parse("version = 1\n[reader]\nhome.short = 3\n").unwrap_err();
    assert!(e.message.contains("action name"));
    let e = parse("version = 1\n[settings]\nlong_press_ms = 5\n").unwrap_err();
    assert!(e.message.contains("200..3000"));
    let e =
        parse("version = 1\n[reader]\nhome.short = \"back\"\nhome.short = \"menu\"\n").unwrap_err();
    assert!(e.message.contains("duplicate"));
    let e = parse("version = 1\nnonsense\n").unwrap_err();
    assert!(e.message.contains("key = value"));
}

#[test]
fn comment_hash_inside_string() {
    let p = parse("version = 1\n[reader]\nhome.short = \"back\" # c\n").unwrap();
    assert_eq!(
        p.keymap
            .action(Context::Reader, LogicalKey::Home, PressKind::Short),
        Action::Back
    );
}

#[test]
fn edits_swap_reset() {
    let mut k = Keymap::defaults();
    k.swap_page_keys();
    assert_eq!(
        k.action(Context::Ui, LogicalKey::PageBack, PressKind::Short),
        Action::NextPage
    );
    k.swap_page_keys();
    assert!(k.is_default());
    k.set(
        Context::Reader,
        LogicalKey::Home,
        PressKind::Long,
        Action::Sleep,
    );
    assert!(!k.is_default());
    k.reset(Context::Reader, LogicalKey::Home, PressKind::Long);
    assert!(k.is_default());
    assert!(k.set_long_press_ms(10).is_err());
    assert!(k.set_double_press_ms(50).is_err());
    assert!(k.set_double_press_ms(0).is_ok());
}

#[test]
fn codes_map() {
    for c in [109, 115, 402] {
        assert_eq!(LogicalKey::from_code(c), Some(LogicalKey::PageBack));
    }
    for c in [104, 403] {
        assert_eq!(LogicalKey::from_code(c), Some(LogicalKey::PageForward));
    }
    assert_eq!(LogicalKey::from_code(114), Some(LogicalKey::Home));
    assert_eq!(LogicalKey::from_code(102), Some(LogicalKey::Home));
    assert_eq!(LogicalKey::from_code(116), Some(LogicalKey::Power));
    assert_eq!(LogicalKey::from_code(999), None);
    for a in Action::ALL {
        assert_eq!(Action::from_name(a.name()), Some(a));
    }
}

#[test]
fn short_press() {
    let mut r = Resolver::new(Keymap::defaults(), Context::Reader);
    assert!(r.feed(ev(104, true, 100)).is_empty());
    assert_eq!(
        r.feed(ev(104, false, 200)),
        vec![pr(
            LogicalKey::PageForward,
            PressKind::Short,
            Action::NextPage,
            200
        )]
    );
}

#[test]
fn long_press_on_release_and_on_tick() {
    let mut k = Keymap::defaults();
    k.set(
        Context::Reader,
        LogicalKey::PageForward,
        PressKind::Long,
        Action::NextChapter,
    );
    let mut r = Resolver::new(k.clone(), Context::Reader);
    r.feed(ev(403, true, 0));
    assert_eq!(r.next_deadline(), Some(600));
    assert!(r.tick(599).is_empty());
    assert_eq!(
        r.tick(650),
        vec![pr(
            LogicalKey::PageForward,
            PressKind::Long,
            Action::NextChapter,
            600
        )]
    );
    assert!(r.feed(ev(403, false, 900)).is_empty());
    // without ticks
    let mut r = Resolver::new(k, Context::Reader);
    r.feed(ev(104, true, 0));
    assert_eq!(
        r.feed(ev(104, false, 700)),
        vec![pr(
            LogicalKey::PageForward,
            PressKind::Long,
            Action::NextChapter,
            600
        )]
    );
}

#[test]
fn threshold_configurable() {
    let mut k = Keymap::defaults();
    k.set_long_press_ms(1000).unwrap();
    let mut r = Resolver::new(k, Context::Ui);
    r.feed(ev(102, true, 0));
    let o = r.feed(ev(102, false, 700));
    assert_eq!(
        o,
        vec![pr(LogicalKey::Home, PressKind::Short, Action::Home, 700)]
    );
}

#[test]
fn double_press() {
    let mut k = Keymap::defaults();
    k.set_double_press_ms(300).unwrap();
    k.set(
        Context::Reader,
        LogicalKey::Home,
        PressKind::Double,
        Action::ToggleFrontlight,
    );
    let mut r = Resolver::new(k, Context::Reader);
    r.feed(ev(102, true, 0));
    assert!(r.feed(ev(102, false, 50)).is_empty()); // held back
    r.feed(ev(102, true, 200));
    assert_eq!(
        r.feed(ev(102, false, 250)),
        vec![pr(
            LogicalKey::Home,
            PressKind::Double,
            Action::ToggleFrontlight,
            250
        )]
    );
    // single press resolves after the window
    r.feed(ev(102, true, 1000));
    assert!(r.feed(ev(102, false, 1050)).is_empty());
    assert_eq!(r.next_deadline(), Some(1351));
    assert_eq!(
        r.tick(1400),
        vec![pr(LogicalKey::Home, PressKind::Short, Action::Home, 1350)]
    );
    // other keys unaffected
    r.feed(ev(158, true, 2000));
    assert_eq!(r.feed(ev(158, false, 2010)).len(), 1);
}

#[test]
fn pending_short_flushed_by_other_key_event() {
    let mut k = Keymap::defaults();
    k.set_double_press_ms(300).unwrap();
    k.set(
        Context::Reader,
        LogicalKey::Home,
        PressKind::Double,
        Action::Sleep,
    );
    let mut r = Resolver::new(k, Context::Reader);
    r.feed(ev(102, true, 0));
    r.feed(ev(102, false, 10));
    let o = r.feed(ev(104, true, 500));
    assert_eq!(
        o,
        vec![pr(LogicalKey::Home, PressKind::Short, Action::Home, 310)]
    );
}

#[test]
fn context_matters_and_unknown_code() {
    let mut k = Keymap::defaults();
    k.set(
        Context::Ui,
        LogicalKey::Power,
        PressKind::Short,
        Action::None,
    );
    let mut r = Resolver::new(k, Context::Ui);
    r.feed(ev(116, true, 0));
    assert_eq!(
        r.feed(ev(116, false, 10)),
        vec![pr(LogicalKey::Power, PressKind::Short, Action::None, 10)]
    );
    r.set_context(Context::Reader);
    r.feed(ev(116, true, 20));
    assert_eq!(
        r.feed(ev(116, false, 30))[0],
        pr(LogicalKey::Power, PressKind::Short, Action::Sleep, 30)
    );
    assert_eq!(
        r.feed(ev(777, true, 40)),
        vec![Output::Unknown {
            code: 777,
            time_ms: 40
        }]
    );
}

#[test]
fn autorepeat_down_ignored() {
    let mut r = Resolver::new(Keymap::defaults(), Context::Reader);
    r.feed(ev(104, true, 0));
    r.feed(ev(104, true, 100));
    assert_eq!(r.feed(ev(104, false, 200)).len(), 1);
}

#[test]
fn test_view() {
    let mut v = TestView::new(Keymap::defaults(), Context::Reader);
    assert_eq!(v.headline().title, "Press a key");
    v.feed(ev(104, true, 0));
    v.feed(ev(104, false, 50));
    let h = v.headline();
    assert_eq!(h.title, "page_forward (short press)");
    assert_eq!(h.detail, "does: Next page");
    for i in 0..12 {
        v.feed(ev(158, true, 1000 + i * 10));
        v.feed(ev(158, false, 1005 + i * 10));
    }
    assert_eq!(v.history().len(), 8);
    v.feed(ev(55, true, 5000));
    assert_eq!(v.headline().title, "unknown key, code 55");
    assert_eq!(v.last_raw().unwrap().code, 55);
}

#[test]
fn atomic_write_and_load() {
    let dir = std::env::temp_dir().join(format!("buttons-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("keymap.toml");
    assert!(load(&p).warnings.is_empty());
    let mut k = Keymap::defaults();
    k.set(
        Context::Reader,
        LogicalKey::Menu,
        PressKind::Long,
        Action::RefreshScreen,
    );
    save(&p, &k).unwrap();
    assert!(!dir.join(".keymap.toml.tmp").exists());
    assert_eq!(load(&p).keymap, k);
    std::fs::write(&p, "version = 1\n[reader\n").unwrap();
    let l = load(&p);
    assert_eq!(l.keymap, Keymap::defaults());
    assert_eq!(l.warnings.len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn describes_usb_keyboard_keys() {
    use rosie_app::{Mods, TypedKey};
    let k = |code, ch, down, repeat, mods| TypedKey {
        code,
        down,
        repeat,
        mods,
        ch,
        time_ms: 0,
    };
    let shift = Mods {
        shift: true,
        ctrl: true,
        ..Mods::default()
    };
    assert_eq!(
        app::describe_typed(&k(30, Some('A'), true, false, shift)),
        "code 30 'A' down shift ctrl"
    );
    assert_eq!(
        app::describe_typed(&k(14, None, false, false, Mods::default())),
        "code 14 up"
    );
    assert_eq!(
        app::describe_typed(&k(30, Some('a'), true, true, Mods::default())),
        "code 30 'a' repeat"
    );
}
