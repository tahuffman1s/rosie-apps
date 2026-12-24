//! Drives the app headless on the sim platform with scripted touches and keys, then looks at
//! what it saved. Coordinates are those of the 825x1200 screen (docs/screenshots/almanac-*.png).

use std::path::Path;

use rosie_almanac::places::PLACES;
use rosie_almanac::store::Save;
use rosie_almanac::ui::{demo, AlmanacApp, PER_PAGE};
use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};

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

fn run(root: &Path, app: AlmanacApp, script: &str) -> i32 {
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(app, p, env_for(root)).unwrap()
}

fn saved(root: &Path) -> Option<String> {
    Save::load(&root.join("data/state.json")).place
}

const PLACE_BUTTON: &str = "tap 602 1152\n";
const MONTH_BUTTON: &str = "tap 221 1152\n";

/// A tap on the `i`th place of the page shown.
fn row(i: usize) -> String {
    format!("tap 300 {}\n", 155 + i * 72)
}

#[test]
fn a_place_is_chosen_from_the_list_and_kept() {
    let d = tempfile::tempdir().unwrap();
    // The big button of a first start, the page key, the third place.
    let script = format!("tap 412 677\nkey pageforward\n{}key home\n", row(2));
    assert_eq!(
        run(
            d.path(),
            demo::scene(&env_for(d.path()), "noplace"),
            &script
        ),
        0
    );
    assert_eq!(saved(d.path()).as_deref(), Some(PLACES[PER_PAGE + 2].name));

    // The list opens on the page of the place chosen; London is chosen in the scene.
    let london = PLACES.iter().position(|p| p.name == "London").unwrap();
    let script = format!("{PLACE_BUTTON}{}key home\n", row(0));
    assert_eq!(
        run(d.path(), demo::scene(&env_for(d.path()), "day"), &script),
        0
    );
    assert_eq!(
        saved(d.path()).as_deref(),
        Some(PLACES[london / PER_PAGE * PER_PAGE].name)
    );
}

#[test]
fn back_leads_from_the_month_to_the_day_and_out() {
    let d = tempfile::tempdir().unwrap();
    // To the month and back; there the place button works again, so it was the day's page.
    let script = format!(
        "{MONTH_BUTTON}tap 620 1152\nkey back\n{PLACE_BUTTON}{}key back\n",
        row(1)
    );
    assert_eq!(
        run(d.path(), demo::scene(&env_for(d.path()), "day"), &script),
        0
    );
    assert!(saved(d.path()).is_some());
    // A tap on a day of the month leads to its page too.
    let d = tempfile::tempdir().unwrap();
    let script = format!(
        "{MONTH_BUTTON}tap 412 560\n{PLACE_BUTTON}{}key back\n",
        row(1)
    );
    assert_eq!(
        run(d.path(), demo::scene(&env_for(d.path()), "day"), &script),
        0
    );
    assert!(saved(d.path()).is_some());
}

#[test]
fn every_scene_draws_and_takes_every_key() {
    for name in demo::SCENES {
        let d = tempfile::tempdir().unwrap();
        let script =
            "tap 158 1080\ntap 665 1080\nkey pageforward\nkey pageback\ntap 412 1080\nkey home\n";
        assert_eq!(
            run(d.path(), demo::scene(&env_for(d.path()), name), script),
            0,
            "{name}"
        );
        assert_eq!(saved(d.path()), None, "{name}");
    }
}
