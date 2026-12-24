//! CalDAV UI flows, headless on the sim, against the in-process fake server. Messages are
//! delivered through the app's probe queue (see `ui::probe`), one per tick.
mod support;
mod ui_harness;

use rosie_app::rosie_ui::widget::KeyPress;
use rosie_calendar::caldav::CalDav;
use rosie_calendar::civil::Date;
use rosie_calendar::ui::add_account::Field;
use rosie_calendar::ui::{Mode, Msg};
use std::fs;
use support::*;
use ui_harness::*;

/// Same, with the real fake-server address typed in.
fn add_flow_for(f: &Fake, user: &str, pass: &str, then: Msg) -> Vec<Msg> {
    let mut m = vec![
        Msg::OpenAccounts,
        Msg::AddAccount,
        Msg::FormToggleHttp,
        Msg::FormFocus(Field::Server, 0),
    ];
    m.extend(type_text(&f.base()));
    m.push(Msg::Key(KeyPress::Enter));
    m.extend(type_text(user));
    m.push(Msg::Key(KeyPress::Enter));
    m.extend(type_text(pass));
    m.push(Msg::Key(KeyPress::Enter));
    m.push(then);
    m
}

fn rig_with_account(f: &Fake) -> Rig {
    let rig = Rig::new();
    let (p, _) = rig.run(add_flow_for(f, USER, PASS, Msg::FormAdd), 80);
    assert_eq!(p.borrow().screen, "accounts");
    rig
}

fn service(rig: &Rig) -> CalDav {
    CalDav::open(&rig.data().join("caldav"), &rig.events(), real_factory()).unwrap()
}

#[test]
fn wrong_password_shows_the_error() {
    let f = Fake::start();
    let rig = Rig::new();
    let (p, _) = rig.run(add_flow_for(&f, USER, "wrong", Msg::FormAdd), 60);
    let p = p.borrow();
    assert_eq!(p.screen, "add-account");
    assert_eq!(p.form_status, "Wrong user name or password.");
    assert!(service(&rig).accounts().is_empty());
}

#[test]
fn test_connection_reports_the_calendar_count() {
    let f = Fake::start();
    let rig = Rig::new();
    let (p, _) = rig.run(add_flow_for(&f, USER, PASS, Msg::FormTest), 60);
    assert_eq!(p.borrow().form_status, "Connected: 2 calendars");
    assert!(service(&rig).accounts().is_empty(), "testing saves nothing");
}

#[test]
fn right_password_lists_the_calendars() {
    let f = Fake::start();
    f.put_event("s1", "Server one", "20261215T100000Z");
    let rig = rig_with_account(&f);
    let (p, _) = rig.run(vec![Msg::OpenAccounts], 5);
    let p = p.borrow();
    assert_eq!(
        p.accounts_calendars,
        vec![
            ("Personal & Co".to_string(), true),
            ("Work".to_string(), true)
        ]
    );
    // The password is in the secret file only, never in accounts.json.
    let acc = fs::read_to_string(rig.data().join("caldav/accounts.json")).unwrap();
    assert!(!acc.contains(PASS));
}

fn month_count(p: &rosie_calendar::ui::probe::Probe, d: Date) -> usize {
    p.borrow()
        .month
        .iter()
        .find(|(x, _)| *x == d)
        .map(|x| x.1)
        .unwrap_or(999)
}

#[test]
fn hiding_a_calendar_removes_its_events_from_the_month() {
    let f = Fake::start();
    f.put_event("s1", "Server one", "20261215T100000Z");
    let rig = rig_with_account(&f);
    let (p, _) = rig.run(vec![], 30);
    assert_eq!(month_count(&p, Date::ymd(2026, 12, 15)), 1);
    let id = service(&rig)
        .calendars()
        .into_iter()
        .find(|c| c.name == "Personal & Co")
        .unwrap()
        .id;
    let (p, _) = rig.run(
        vec![Msg::OpenAccounts, Msg::ToggleCal(id.clone()), Msg::Back],
        10,
    );
    assert_eq!(month_count(&p, Date::ymd(2026, 12, 15)), 0);
    assert!(
        !service(&rig)
            .calendars()
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .visible
    );
    // and back on
    let (p, _) = rig.run(vec![Msg::OpenAccounts, Msg::ToggleCal(id), Msg::Back], 10);
    assert_eq!(month_count(&p, Date::ymd(2026, 12, 15)), 1);
}

#[test]
fn agenda_lists_local_and_remote_events_in_order() {
    let f = Fake::start();
    f.put_event("s1", "Server late", "20261220T100000Z");
    f.put_event("s2", "Server early", "20261210T080000Z");
    let rig = rig_with_account(&f);
    fs::write(
        rig.events().join("l.ics"),
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:l\r\nDTSTART:20261212T090000\r\nSUMMARY:Local mid\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    let (p, _) = rig.run(vec![Msg::SetMode(Mode::Agenda)], 30);
    assert_eq!(
        p.borrow().agenda,
        [
            "Server early [Personal & Co]",
            "Local mid [Local]",
            "Server late [Personal & Co]"
        ]
    );
}

#[test]
fn editor_calendar_picker_cycles_writable_calendars_only() {
    let f = Fake::start();
    let rig = rig_with_account(&f);
    let (p, _) = rig.run(vec![Msg::NewEvent], 5);
    assert_eq!(
        p.borrow().editor_choices,
        ["Local", "Personal & Co"],
        "read-only Work is not offered"
    );
    assert_eq!(p.borrow().editor_cal, "Local");
    let (p, _) = rig.run(vec![Msg::NewEvent, Msg::CycleCalendar], 5);
    assert_eq!(p.borrow().editor_cal, "Personal & Co");
    let (p, _) = rig.run(
        vec![Msg::NewEvent, Msg::CycleCalendar, Msg::CycleCalendar],
        5,
    );
    assert_eq!(p.borrow().editor_cal, "Local");
}

/// Put an event the server "sent" into the cache of the read-only Work calendar.
fn seed_work_event(rig: &Rig, uid: &str, summary: &str, start: &str) {
    use rosie_calendar::caldav::accounts::AccountStore;
    use rosie_calendar::caldav::cache::Cache;
    let base = rig.data().join("caldav");
    let a = AccountStore::load(&base).unwrap();
    let acc = &a.accounts[0];
    let cfg = acc
        .calendars
        .iter()
        .find(|c| c.displayname == "Work")
        .unwrap();
    let mut c = Cache::load(&a.calendar_dir(&acc.id, cfg)).unwrap();
    let href = format!("{WORK}{uid}.ics");
    c.remote_put(
        &href,
        Some("\"e1\"".into()),
        &ics(uid, summary, start),
        false,
    );
    c.save_all().unwrap();
}

#[test]
fn read_only_event_opens_a_detail_without_save() {
    let f = Fake::start();
    let mut rig = rig_with_account(&f);
    seed_work_event(&rig, "w1", "Work thing", "20261214T100000Z");
    rig.offline = true; // keep the seeded cache: the fake's Work calendar is empty
    let svc = service(&rig);
    let work = svc
        .calendars()
        .iter()
        .position(|c| c.name == "Work")
        .unwrap() as u32
        + 1;
    let (p, _) = rig.run(vec![Msg::OpenEvent(work, "w1".into())], 10);
    let p = p.borrow();
    assert_eq!(p.screen, "detail");
    assert!(!p.has_save && !p.has_delete && p.read_only_label);
}

#[test]
fn new_event_in_a_remote_calendar_reaches_the_server() {
    let f = Fake::start();
    let rig = rig_with_account(&f);
    let acc = service(&rig).accounts()[0].id.clone();
    let mut m = vec![Msg::NewEvent, Msg::CycleCalendar];
    m.extend(type_text("remote hello"));
    m.extend([Msg::Key(KeyPress::Hide), Msg::Save, Msg::SyncNow(acc)]);
    rig.run(m, 60);
    let n = f.log().iter().filter(|l| l.method == "PUT").count();
    assert_eq!(n, 1);
    assert!(
        fs::read_dir(rig.events()).unwrap().next().is_none(),
        "nothing written to Local"
    );
}

#[test]
fn cloud_button_and_add_button_open_the_accounts_screens_by_touch() {
    use rosie_app::rosie_platform::sim::headless_in;
    use rosie_app::rosie_platform::{Event, TouchPhase};
    use rosie_app::run_with;
    let rig = Rig::new();
    let mut app = rig.app();
    let probe = app.probe();
    let (p, h) = headless_in(rig.root.path());
    let tap = |x, y, t: u64| {
        let e = move |phase, time_ms| {
            vec![Event::Touch {
                id: 0,
                phase,
                x,
                y,
                time_ms,
            }]
        };
        vec![e(TouchPhase::Down, t), e(TouchPhase::Up, t + 60)]
    };
    let mut s = vec![];
    s.extend(tap(757, 148, 1500)); // cloud
    h.borrow_mut().script = s.into();
    run_with(app, p, rig.env()).unwrap();
    assert_eq!(probe.borrow().screen, "accounts");

    let mut app = rig.app();
    let probe = app.probe();
    let (p, h) = headless_in(rig.root.path());
    let mut s = tap(757, 148, 1500);
    s.extend(tap(412, 1150, 2500)); // Add account
    h.borrow_mut().script = s.into();
    run_with(app, p, rig.env()).unwrap();
    assert_eq!(probe.borrow().screen, "add-account");
}
