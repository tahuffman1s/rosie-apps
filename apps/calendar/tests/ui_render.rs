//! Renders the CalDAV screens to PNG for documentation. Does nothing unless
//! `ROSIE_RENDER_DIR` names an output folder:
//!   ROSIE_RENDER_DIR=/some/dir cargo test -p rosie-calendar --test ui_render
mod support;
mod ui_harness;

use rosie_app::rosie_ui::widget::KeyPress;
use rosie_calendar::caldav::accounts::AccountStore;
use rosie_calendar::caldav::cache::Cache;
use rosie_calendar::caldav::CalDav;
use rosie_calendar::civil::Date;
use rosie_calendar::ui::add_account::Field;
use rosie_calendar::ui::{Mode, Msg};
use std::fs;
use std::path::{Path, PathBuf};
use support::*;
use ui_harness::*;

fn seed_local(rig: &Rig) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("sim/data");
    for e in fs::read_dir(src).unwrap().flatten() {
        fs::copy(e.path(), rig.events().join(e.file_name())).unwrap();
    }
}

fn add_msgs(f: &Fake, pass: &str, last: Vec<Msg>) -> Vec<Msg> {
    let mut m = vec![
        Msg::OpenAccounts,
        Msg::AddAccount,
        Msg::FormToggleHttp,
        Msg::FormFocus(Field::Server, 0),
    ];
    m.extend(type_text(&f.base()));
    m.push(Msg::Key(KeyPress::Enter));
    m.extend(type_text(USER));
    m.push(Msg::Key(KeyPress::Enter));
    m.extend(type_text(pass));
    m.push(Msg::Key(KeyPress::Enter));
    m.extend(last);
    m
}

fn shot(rig: &Rig, out: &Path, name: &str, msgs: Vec<Msg>, secs: usize) {
    let (_, h) = rig.run(msgs, secs);
    h.borrow()
        .save_png(&out.join(format!("{name}.png")))
        .unwrap();
}

#[test]
fn render_caldav_screens() {
    let Some(out) = std::env::var_os("ROSIE_RENDER_DIR").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let f = Fake::start();
    f.put_event("srv1", "Team sync (server)", "20261208T150000Z");
    f.put_event("srv2", "Dinner with Sam", "20261210T183000Z");
    f.put_event("srv3", "Review", "20261215T100000Z");
    let mut rig = Rig::new();
    seed_local(&rig);
    // empty and error forms first: no account yet
    let base = vec![Msg::OpenAccounts, Msg::AddAccount];
    shot(&rig, &out, "add-account-empty", base.clone(), 3);
    let mut kb = base.clone();
    kb.push(Msg::FormFocus(Field::Server, 0));
    kb.extend(type_text("https://caldav.example.org"));
    shot(&rig, &out, "add-account-keyboard", kb, 3);
    let mut http = base.clone();
    http.push(Msg::FormToggleHttp);
    shot(&rig, &out, "add-account-http", http, 3);
    shot(
        &rig,
        &out,
        "add-account-error",
        add_msgs(&f, "wrong", vec![Msg::FormAdd]),
        60,
    );

    // the real account, plus a hidden third calendar
    shot(
        &rig,
        &out,
        "accounts-after-add",
        add_msgs(&f, PASS, vec![Msg::FormAdd]),
        80,
    );
    let base_dir = rig.data().join("caldav");
    {
        let mut a = AccountStore::load(&base_dir).unwrap();
        let mut fam = a.accounts[0].calendars[0].clone();
        fam.href = fam.href.replace("personal", "family");
        fam.url = fam.url.replace("personal", "family");
        fam.displayname = "Family".into();
        fam.visible = false;
        fam.last_sync = 0;
        a.accounts[0].calendars.push(fam);
        a.save().unwrap();
    }
    let svc = CalDav::open(&base_dir, &rig.events(), real_factory()).unwrap();
    let id = svc.accounts()[0].id.clone();
    let work = svc
        .calendars()
        .iter()
        .position(|c| c.name == "Work")
        .unwrap() as u32
        + 1;
    let personal = svc
        .calendars()
        .iter()
        .position(|c| c.name == "Personal & Co")
        .unwrap() as u32
        + 1;

    shot(&rig, &out, "accounts", vec![Msg::OpenAccounts], 60);
    shot(
        &rig,
        &out,
        "remove-account",
        vec![Msg::OpenAccounts, Msg::AskRemove(id)],
        60,
    );
    // keep the seeded Work event: the fake server says Work is empty
    {
        let a = AccountStore::load(&base_dir).unwrap();
        // a Work event as the server would have sent it (the fake's Work calendar is empty)
        let acc = &a.accounts[0];
        let cfg = acc
            .calendars
            .iter()
            .find(|c| c.displayname == "Work")
            .unwrap();
        let mut c = Cache::load(&a.calendar_dir(&acc.id, cfg)).unwrap();
        c.remote_put(
            &format!("{WORK}w1.ics"),
            Some("\"e1\"".into()),
            &ics("w1", "Planning (read-only)", "20261210T090000Z"),
            false,
        );
        c.save_all().unwrap();
    }
    rig.offline = true;
    shot(&rig, &out, "month", vec![], 10);
    shot(&rig, &out, "agenda", vec![Msg::SetMode(Mode::Agenda)], 10);
    shot(
        &rig,
        &out,
        "day",
        vec![Msg::PickDay(Date::ymd(2026, 12, 10))],
        10,
    );
    shot(
        &rig,
        &out,
        "detail-read-only",
        vec![Msg::OpenEvent(work, "w1".into())],
        10,
    );
    shot(
        &rig,
        &out,
        "editor-calendar-row",
        vec![Msg::OpenEvent(personal, "srv2".into())],
        10,
    );
}
