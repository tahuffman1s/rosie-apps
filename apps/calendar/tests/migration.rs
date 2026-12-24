//! A 0.2.0 data set (sim/data/*.ics in the events folder, a `last-check` file, no caldav
//! folder) must keep working untouched with the CalDAV-capable app, with and without a
//! network; and a local event can be moved to a remote calendar.
mod support;
mod ui_harness;

use rosie_app::rosie_ui::widget::KeyPress;
use rosie_calendar::caldav::CalDav;
use rosie_calendar::store::Store;
use rosie_calendar::ui::add_account::Field;
use rosie_calendar::ui::{sim_now, Msg};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use support::*;
use ui_harness::*;

fn seed_020(rig: &Rig) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("sim/data");
    for e in fs::read_dir(src).unwrap().flatten() {
        fs::copy(e.path(), rig.events().join(e.file_name())).unwrap();
    }
    // One hour before the sim clock: the Call Mum reminder (09:15 alarm) is due.
    fs::write(
        rig.data().join("last-check"),
        format!("{}\n", sim_now() - 3600),
    )
    .unwrap();
}

fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| {
            (
                e.file_name().to_string_lossy().to_string(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn upgrade_without_network_changes_nothing() {
    let mut rig = Rig::new();
    rig.offline = true;
    seed_020(&rig);
    let before = snapshot(&rig.events());
    let n = Store::open(rig.events()).unwrap().events().len();
    assert_eq!(before.len(), 13);
    let (p, _) = rig.run(vec![], 120);
    {
        let p = p.borrow();
        assert_eq!(p.screen, "browse");
        assert_eq!(p.event_count, n);
        assert_eq!(p.banner, 1, "the reminder state was read");
        assert_eq!(p.status, "", "no accounts: no sync line");
        let dec8 = p.month.iter().find(|(d, _)| d.day == 8).unwrap().1;
        assert!(dec8 >= 1);
    }
    assert_eq!(
        snapshot(&rig.events()),
        before,
        "event files are byte-identical"
    );
    // Nothing new in the app data folder but the reminder state.
    let names: Vec<String> = fs::read_dir(rig.data())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, ["last-check"]);
}

#[test]
fn upgrade_then_add_account_and_move_an_event_to_it() {
    let f = Fake::start();
    let rig = Rig::new();
    seed_020(&rig);
    let before = snapshot(&rig.events());

    // Add the account through the UI.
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
    m.extend(type_text(PASS));
    m.extend([Msg::Key(KeyPress::Enter), Msg::FormAdd]);
    let (p, _) = rig.run(m, 80);
    assert_eq!(p.borrow().screen, "accounts");
    assert_eq!(
        snapshot(&rig.events()),
        before,
        "adding an account leaves local files alone"
    );

    // Move "Lunch" to the remote calendar with the editor's Calendar row.
    let svc = CalDav::open(&rig.data().join("caldav"), &rig.events(), real_factory()).unwrap();
    let acc = svc.accounts()[0].id.clone();
    let m = vec![
        Msg::OpenEvent(0, "lunch@sample".into()),
        Msg::CycleCalendar,
        Msg::Save,
        Msg::SyncNow(acc),
    ];
    rig.run(m, 80);
    assert!(f.has("lunch@sample"), "the event is on the server");
    assert!(
        !rig.events().join("lunch.ics").exists(),
        "and gone from the local folder"
    );
    let mut expect = before;
    expect.remove("lunch.ics");
    // the other local files are untouched
    let now = snapshot(&rig.events());
    for (k, v) in &expect {
        if k != "lunch.ics" {
            assert_eq!(now.get(k), Some(v), "{k}");
        }
    }
    assert_eq!(now.len(), 12);
}
