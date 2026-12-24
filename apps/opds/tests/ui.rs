//! Drives the app headless on the sim platform with scripted touches, then looks at what it
//! saved. Coordinates are those of the 825x1200 screen (see docs/screenshots/opds-*.png).

use std::path::Path;
use std::sync::Arc;

use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_opds::store::{Downloads, Sources};
use rosie_opds::ui::demo::{self, FixtureTransport, BOOK_BYTES, ROOT};
use rosie_opds::ui::{OpdsApp, F_URL};
use rosie_opds::worker::Worker;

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
fn run(root: &Path, app: OpdsApp, script: &str) -> i32 {
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(app, p, env_for(root)).unwrap()
}

fn fresh(root: &Path) -> OpdsApp {
    OpdsApp::new(
        &env_for(root),
        Worker::new(Arc::new(FixtureTransport::default())),
    )
}

/// An app that already has the fixture library as its only catalog.
fn with_catalog(root: &Path) -> OpdsApp {
    let mut app = fresh(root);
    app.add_fixture_catalog();
    app
}

#[test]
fn a_typed_address_becomes_a_catalog_and_opens() {
    let d = tempfile::tempdir().unwrap();
    // "Add a catalog" on the empty first screen; the address is typed for us; "Add catalog".
    let mut app = fresh(d.path());
    app.fields[F_URL] = "books.example/opds".into();
    assert_eq!(run(d.path(), app, "tap 412 330\nkey back\nkey home\n"), 0);
    assert!(
        Sources::load(&d.path().join("data")).list.is_empty(),
        "leaving the form adds nothing"
    );

    // The form with the address typed and the keyboard open.
    let mut app = demo::scene(&env_for(d.path()), "add-kb");
    app.sources = Sources::default();
    // Enter on the keyboard ("Add"), then the catalog is open: its first shelf, and home.
    assert_eq!(
        run(
            d.path(),
            app,
            "tap 733 1155\nwait 1500\ntap 300 225\nwait 1500\nkey home\n"
        ),
        0
    );
    let s = Sources::load(&d.path().join("data"));
    assert_eq!(s.list.len(), 1);
    assert_eq!(
        (s.list[0].title.as_str(), s.list[0].url.as_str()),
        ("Harbour Library", ROOT)
    );
}

#[test]
fn browse_to_a_book_download_it_and_read_it() {
    let d = tempfile::tempdir().unwrap();
    // The catalog; "New arrivals"; the first book; "Download EPUB"; then the same button reads.
    let script = "tap 300 160\nwait 1500\ntap 300 225\nwait 1500\ntap 300 225\nwait 1500\ntap 412 497\nwait 1500\nwait 1500\ntap 412 497\n";
    assert_eq!(run(d.path(), with_catalog(d.path()), script), 0);
    let dl = Downloads::load(&d.path().join("data"));
    assert_eq!(dl.books.len(), 1);
    let b = &dl.books[0];
    assert_eq!(
        (b.title.as_str(), b.author.as_str(), b.from.as_str()),
        (
            "Moby-Dick; or, The Whale",
            "Herman Melville",
            "Harbour Library"
        )
    );
    assert_eq!(
        b.path,
        d.path()
            .join("books/OPDS/Moby-Dick; or, The Whale - Herman Melville.epub")
    );
    assert!(std::fs::read(&b.path).unwrap().starts_with(BOOK_BYTES));
    // Reading hands the file to Rosie and leaves.
    let request = std::fs::read_to_string(d.path().join("data/request.toml")).unwrap();
    assert!(
        request.starts_with("open = ") && request.contains("Moby-Dick"),
        "{request}"
    );
}

#[test]
fn more_brings_the_next_part_of_a_shelf() {
    let d = tempfile::tempdir().unwrap();
    let mut app = demo::scene(&env_for(d.path()), "books");
    app.settle();
    // "More…" under the eight books, then the last book of the second part (only for sale).
    assert_eq!(run(d.path(), app, "tap 300 803\nwait 1500\ntap 300 1020\nwait 1500\nkey back\nkey back\nkey back\nkey home\n"), 0);
}

#[test]
fn search_from_the_keyboard() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "browse");
    // The search field; w-h-a-l-e; Search; the second result; back to the results.
    let script = "tap 400 150\ntap 128 920\ntap 502 998\ntap 50 998\ntap 774 998\ntap 209 920\ntap 733 1155\nwait 1500\ntap 300 297\nwait 1500\nkey back\nkey home\n";
    assert_eq!(run(d.path(), app, script), 0);
}

#[test]
fn a_catalog_is_removed_after_asking() {
    let d = tempfile::tempdir().unwrap();
    // Hold the catalog; Remove; Remove.
    assert_eq!(
        run(
            d.path(),
            with_catalog(d.path()),
            "long 300 160\ntap 412 582\ntap 412 323\nkey home\n"
        ),
        0
    );
    assert!(Sources::load(&d.path().join("data")).list.is_empty());
    // Asked, and kept.
    assert_eq!(
        run(
            d.path(),
            with_catalog(d.path()),
            "long 300 160\ntap 412 582\ntap 412 419\nkey home\n"
        ),
        0
    );
    assert_eq!(Sources::load(&d.path().join("data")).list.len(), 1);
}

#[test]
fn a_downloaded_book_is_deleted_with_its_file() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "downloads");
    let first = app.downloads.books[0].path.clone();
    assert!(first.is_file());
    // Hold the first book; Delete.
    assert_eq!(
        run(d.path(), app, "long 300 160\ntap 412 323\nkey home\n"),
        0
    );
    assert!(!first.exists());
    assert_eq!(Downloads::load(&d.path().join("data")).books.len(), 2);
}

#[test]
fn every_scene_draws() {
    for s in [
        "empty",
        "home",
        "add",
        "add-kb",
        "add-error",
        "add-login",
        "notcatalog",
        "source",
        "remove",
        "browse",
        "search",
        "offline",
        "login",
        "results",
        "noresults",
        "books",
        "books-2",
        "book",
        "book-saved",
        "downloading",
        "locked",
        "downloads",
        "delete",
    ] {
        let d = tempfile::tempdir().unwrap();
        let app = demo::scene(&env_for(d.path()), s);
        assert_eq!(run(d.path(), app, "wait 1500\nkey pageforward\nswipe 600 700 200 700\nkey back\nkey back\nkey back\nkey back\n"), 0, "{s}");
    }
}

#[test]
fn addresses_as_typed() {
    assert_eq!(
        OpdsApp::candidates(" books.example/opds "),
        ["https://books.example/opds", "http://books.example/opds"]
    );
    assert_eq!(
        OpdsApp::candidates("192.168.1.20:8080/opds"),
        [
            "https://192.168.1.20:8080/opds",
            "http://192.168.1.20:8080/opds"
        ]
    );
    assert_eq!(
        OpdsApp::candidates("http://nas.local/opds"),
        ["http://nas.local/opds"]
    );
    assert_eq!(
        OpdsApp::candidates("opds://books.example/opds"),
        ["https://books.example/opds", "http://books.example/opds"]
    );
    assert!(OpdsApp::candidates("tech news").is_empty());
    assert!(OpdsApp::candidates("").is_empty());
}
