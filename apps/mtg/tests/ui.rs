//! Drives the app headless on the sim platform with scripted touches, then looks at what it
//! saved. Coordinates are those of the 825x1200 screen (see docs/screenshots/mtg-*.png).

use std::path::Path;
use std::sync::Arc;

use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_mtg::game::Game;
use rosie_mtg::net::Worker;
use rosie_mtg::scryfall::Card;
use rosie_mtg::ui::demo::{self, FixtureTransport};
use rosie_mtg::ui::MtgApp;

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

/// Run `app` through `script`; the exit code.
fn run(root: &Path, app: MtgApp, script: &str) -> i32 {
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(app, p, env_for(root)).unwrap()
}

/// A new app with the table upright (the taps below are written for that).
fn fresh(root: &Path) -> MtgApp {
    let mut app = sideways(root);
    app.game.landscape = false;
    app
}

/// A new app as it starts: the table turned a quarter, its top at the screen's left edge.
fn sideways(root: &Path) -> MtgApp {
    MtgApp::new(
        &env_for(root),
        Worker::new(Arc::new(FixtureTransport::default())),
    )
}

fn saved(root: &Path) -> Game {
    Game::load(&root.join("data/game.json"))
}

#[test]
fn taps_on_the_table_move_life_on_both_sides() {
    let d = tempfile::tempdir().unwrap();
    // Player 1 sits across (upside down): its minus is on the screen's right. Player 3 is
    // bottom right, player 4 bottom left; a long press is 5.
    let code = run(
        d.path(),
        fresh(d.path()),
        "tap 300 300\ntap 300 300\ntap 300 300\ntap 100 300\ntap 700 850\nlong 100 850\nkey home\n",
    );
    assert_eq!(code, 0);
    let g = saved(d.path());
    assert_eq!(
        g.players.iter().map(|p| p.life).collect::<Vec<_>>(),
        [38, 40, 41, 35]
    );
}

#[test]
fn the_table_starts_sideways_and_taps_follow_it() {
    let d = tempfile::tempdir().unwrap();
    // Sideways, the far side is the screen's left half and player 2 its upper panel, read
    // from the right: its minus is at the top. Player 4 is bottom right, read from the left.
    let code = run(
        d.path(),
        sideways(d.path()),
        "tap 200 180\ntap 200 180\ntap 200 500\ntap 620 1000\nlong 620 700\nkey home\n",
    );
    assert_eq!(code, 0);
    let g = saved(d.path());
    assert!(g.landscape);
    assert_eq!(
        g.players.iter().map(|p| p.life).collect::<Vec<_>>(),
        [40, 39, 40, 44]
    );
    // Quick taps on one total are one line of the log.
    let lines: Vec<String> = g
        .log
        .iter()
        .map(|e| format!("{} {}", e.player + 1, e.text()))
        .collect();
    assert_eq!(
        lines,
        ["2 Life \u{2212}1  \u{2192}  39", "4 Life +4  \u{2192}  44"]
    );
}

#[test]
fn dice_tab_rolls_what_was_asked() {
    let d = tempfile::tempdir().unwrap();
    // Dice tab; one more die (4); 4d8; d20; coin. The app must not fall over on any of them.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            "tap 310 1150\ntap 735 1012\ntap 520 1102\ntap 615 888\ntap 760 888\nkey home\n"
        ),
        0
    );
}

#[test]
fn player_sheet_counts_poison_and_commander_damage() {
    let d = tempfile::tempdir().unwrap();
    // The strip under player 4, then: -5, poison +, +, commander damage from player 1 three times.
    let script = "tap 200 1050\ntap 224 264\ntap 735 365\ntap 735 365\ntap 735 584\ntap 735 584\ntap 735 584\ntap 525 584\nkey back\nkey home\n";
    assert_eq!(run(d.path(), fresh(d.path()), script), 0);
    let g = saved(d.path());
    let p = &g.players[3];
    assert_eq!((p.life, p.poison, p.cmd), (33, 2, [2, 0, 0, 0]));
    assert!(g.players[..3].iter().all(|p| p.life == 40 && p.poison == 0));
}

#[test]
fn undo_and_the_game_coming_back() {
    let d = tempfile::tempdir().unwrap();
    // Two taps, undo one (the left half of the middle strip), leave; then start again and tap.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            "tap 300 850\ntap 300 850\ntap 200 604\nkey home\n"
        ),
        0
    );
    assert_eq!(saved(d.path()).players[3].life, 41);
    assert_eq!(
        run(d.path(), fresh(d.path()), "tap 300 850\nwait 1500\n"),
        0
    );
    assert_eq!(
        saved(d.path()).players[3].life,
        42,
        "saved without leaving, by the tick"
    );
}

#[test]
fn new_game_with_two_players_at_twenty() {
    let d = tempfile::tempdir().unwrap();
    // New game (right half of the strip), "2" players, "20" life, Start new game.
    assert_eq!(run(d.path(), fresh(d.path()), "tap 300 300\ntap 620 604\ntap 170 197\ntap 140 313\ntap 400 589\ntap 600 850\nkey home\n"), 0);
    let g = saved(d.path());
    assert_eq!((g.players.len(), g.start), (2, 20));
    assert_eq!((g.players[0].life, g.players[1].life), (20, 21));
}

#[test]
fn search_open_a_card_and_it_is_kept_as_recent() {
    let d = tempfile::tempdir().unwrap();
    // The results scene has searched "lightning"; the first row is the best match. Then the
    // Rulings and Image parts, which fetch.
    let app = demo::scene(&env_for(d.path()), "results");
    assert_eq!(run(d.path(), app, "wait 1500\ntap 300 272\ntap 505 140\nwait 1500\ntap 318 140\nwait 1500\nkey back\nkey home\n"), 0);
    let recent: Vec<Card> =
        serde_json::from_slice(&std::fs::read(d.path().join("data/recent.json")).unwrap()).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].name(), "Lightning Bolt");
    assert!(
        d.path()
            .join(format!("data/img/{}-0.jpg", recent[0].id))
            .exists(),
        "the picture is kept"
    );
}

#[test]
fn every_scene_draws() {
    for s in [
        "life",
        "life2",
        "life3",
        "upright",
        "player",
        "setup",
        "d6",
        "2d6",
        "d20",
        "coin",
        "first",
        "dice",
        "cards",
        "recent",
        "typing",
        "results",
        "offline",
        "nomatch",
        "card",
        "image",
        "rulings",
        "info",
        "faces",
        "walker",
        "symbols",
        "portrait",
        "log",
        "glossary",
        "4d8",
        "10d6",
        "3d12",
        "2d10",
        "3d4",
        "collection",
        "filter",
        "import",
        "collection-empty",
        "glossary-search",
    ] {
        let d = tempfile::tempdir().unwrap();
        let app = demo::scene(&env_for(d.path()), s);
        assert_eq!(
            run(
                d.path(),
                app,
                "wait 1500\nkey pageforward\nswipe 600 700 200 700\nkey back\n"
            ),
            0,
            "{s}"
        );
    }
}

#[test]
fn a_manabox_export_is_found_and_imported() {
    let d = tempfile::tempdir().unwrap();
    let dl = d.path().join("books/Downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/manabox.csv"),
        dl.join("ManaBox_Collection.csv"),
    )
    .unwrap();
    std::fs::write(dl.join("notes.csv"), "a,b\n1,2\n").unwrap();
    // Collection tab; Import from ManaBox; the only export; then open the first card.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            "tap 577 1150\ntap 457 337\ntap 445 215\ntap 300 260\nwait 1500\nkey back\nkey home\n"
        ),
        0
    );
    let c = rosie_mtg::collection::Collection::load(&d.path().join("data/collection.json"));
    assert_eq!((c.total(), c.different()), (24, 8));
    assert_eq!(c.owned("Lightning Bolt"), (4, 0));
    assert_eq!(c.owned("Jace, the Mind Sculptor"), (1, 1));
}

#[test]
fn keywords_tab_is_searched_from_the_keyboard() {
    let d = tempfile::tempdir().unwrap();
    // Keywords tab; the search field; "w" on the keyboard; Done.
    assert_eq!(
        run(
            d.path(),
            fresh(d.path()),
            "tap 742 1150\ntap 400 140\ntap 147 930\ntap 740 1163\nkey home\n"
        ),
        0
    );
}

#[test]
fn coming_back_to_the_table_refreshes_the_whole_screen() {
    let d = tempfile::tempdir().unwrap();
    let (p, h) = headless_in(d.path());
    // A life tap, player 4's sheet, poison + there, back, then a life tap.
    h.borrow_mut().script =
        parse_script("tap 600 300\ntap 200 1050\ntap 735 365\nkey back\ntap 600 300\nkey home\n")
            .unwrap();
    assert_eq!(run_with(fresh(d.path()), p, env_for(d.path())).unwrap(), 0);
    let st = h.borrow();
    let full: Vec<bool> = st.refreshes.iter().map(|r| r.full).collect();
    // The first picture, and the table coming back: two full refreshes, and the taps
    // on the table before and after are not.
    assert_eq!(full.iter().filter(|f| **f).count(), 2, "{:?}", st.refreshes);
    assert!(!full.last().unwrap(), "a life tap is a partial update");
    assert_eq!(saved(d.path()).players[3].poison, 1);
}
