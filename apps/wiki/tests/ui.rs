//! Drives the app headless on the sim platform with scripted touches, then looks at what it
//! saved. Coordinates are those of the 825x1200 screen (see docs/screenshots/wiki-*.png).

use std::path::Path;

use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_wiki::store::{History, Settings, TextSize};
use rosie_wiki::ui::demo::{self, DEMO_FILE};
use rosie_wiki::ui::WikiApp;
use rosie_wiki::zim::Zim;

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
fn run(root: &Path, app: WikiApp, script: &str) -> i32 {
    let (p, h) = headless_in(root);
    h.borrow_mut().script = parse_script(script).unwrap();
    run_with(app, p, env_for(root)).unwrap()
}

fn read_lately(root: &Path) -> Vec<String> {
    History::load(&root.join("data"))
        .visits
        .into_iter()
        .map(|v| v.title)
        .collect()
}

#[test]
fn every_scene_draws() {
    for s in [
        "home",
        "empty",
        "search",
        "results",
        "article",
        "article-2",
        "table",
        "contents",
        "text",
        "library",
        "book",
        "delete",
        "places",
        "folder",
        "sd",
        "sd-exfat",
        "catalog",
        "languages",
        "projects",
        "edition",
        "edition-small",
        "downloading",
        "paused",
        "offline",
    ] {
        let d = tempfile::tempdir().unwrap();
        let app = demo::scene(&env_for(d.path()), s);
        assert_eq!(run(d.path(), app, "wait 1500\nkey pageforward\nswipe 600 700 200 700\nkey pageback\nkey back\nkey back\nkey back\nkey back\n"), 0, "{s}");
    }
}

#[test]
fn a_title_is_searched_for_opened_and_its_links_followed() {
    let d = tempfile::tempdir().unwrap();
    // "li" is typed and the keyboard is up: the third title is Lighthouse.
    let app = demo::scene(&env_for(d.path()), "search");
    // In the article the link "navigation" of the first paragraph; then back to Lighthouse.
    assert_eq!(
        run(
            d.path(),
            app,
            "tap 300 370\nwait 1500\ntap 102 735\nwait 1500\nkey back\nwait 1500\nkey home\n"
        ),
        0
    );
    let read = read_lately(d.path());
    assert_eq!(&read[..2], ["Lighthouse", "Navigation"], "{read:?}");
    assert_eq!(Settings::load(&d.path().join("data")).last, DEMO_FILE);
}

#[test]
fn enter_opens_the_first_title() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "search");
    // "Open" on the keyboard.
    assert_eq!(run(d.path(), app, "tap 733 1155\nwait 1500\nkey home\n"), 0);
    assert_eq!(read_lately(d.path())[0], "Lifeboat");
}

#[test]
fn main_page_and_the_list_of_what_was_read() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "home");
    // "Main page"; back; the third article read lately (Fresnel lens), and a page on.
    assert_eq!(
        run(
            d.path(),
            app,
            "tap 220 345\nwait 1500\nkey back\ntap 300 617\nwait 1500\nkey pageforward\nkey home\n"
        ),
        0
    );
    let read = read_lately(d.path());
    assert_eq!(
        &read[..3],
        ["Fresnel lens", "Coast Wiki", "Lighthouse"],
        "{read:?}"
    );
}

#[test]
fn a_section_is_gone_to_and_the_type_changed() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "article");
    // Contents (the middle icon of the header); "Characteristics"; then Text: Large, Sans, Done.
    assert_eq!(run(d.path(), app, "wait 1500\ntap 700 75\ntap 300 370\nwait 1500\ntap 637 75\ntap 505 200\ntap 600 315\ntap 412 1135\nkey pageforward\nkey home\n"), 0);
    let s = Settings::load(&d.path().join("data"));
    assert_eq!((s.size, s.serif), (TextSize::Large, false));
}

#[test]
fn an_edition_is_downloaded_from_the_list_and_read() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "catalog");
    // The list arrives; its first (smallest) edition; Download; then the button reads.
    assert_eq!(run(d.path(), app, "wait 1500\ntap 300 370\ntap 412 625\nwait 1500\nwait 1500\nwait 1500\ntap 412 625\nwait 1500\nkey home\n"), 0);
    let file = d
        .path()
        .join("books/wiki/wikipedia_en_knots_maxi_2026-10.zim");
    assert_eq!(
        Zim::open(&file).unwrap().metadata("Title").as_deref(),
        Some("Coast Wiki")
    );
    assert!(
        !d.path().join("data/download.json").exists(),
        "nothing is left to go on with"
    );
    assert_eq!(
        Settings::load(&d.path().join("data")).last,
        "wikipedia_en_knots_maxi_2026-10.zim",
        "Read made it the wiki being read"
    );
}

#[test]
fn the_first_wiki_downloaded_is_the_one_read() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "empty");
    // "Get a wiki" on the empty first screen; the first edition; Download; back to the
    // start, the Read tab, "Main page".
    assert_eq!(run(d.path(), app, "tap 412 297\nwait 1500\ntap 300 370\ntap 412 625\nwait 1500\nwait 1500\nwait 1500\nkey back\nkey back\ntap 206 1150\ntap 220 345\nwait 1500\nkey home\n"), 0);
    assert_eq!(read_lately(d.path()), ["Coast Wiki"]);
}

#[test]
fn an_unfinished_download_is_offered_again_or_discarded() {
    let d = tempfile::tempdir().unwrap();
    let app = demo::scene(&env_for(d.path()), "paused");
    let part = d
        .path()
        .join("books/wiki/wikipedia_en_medicine_nopic_2026-10.zim.part");
    assert!(part.exists());
    // Discard.
    assert_eq!(run(d.path(), app, "tap 610 225\nkey home\n"), 0);
    assert!(!part.exists() && !d.path().join("data/download.json").exists());
}

#[test]
fn a_wiki_is_deleted_after_asking() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("books/wiki").join(DEMO_FILE);
    // Hold it in the library; Delete; Keep.
    let app = demo::scene(&env_for(d.path()), "library");
    assert_eq!(
        run(
            d.path(),
            app,
            "long 300 167\ntap 412 728\ntap 412 451\nkey home\n"
        ),
        0
    );
    assert!(file.exists());
    // Delete; Delete.
    let app = demo::scene(&env_for(d.path()), "library");
    assert_eq!(
        run(
            d.path(),
            app,
            "long 300 167\ntap 412 728\ntap 412 355\nkey home\n"
        ),
        0
    );
    assert!(!file.exists());
    assert!(
        read_lately(d.path()).is_empty(),
        "what was read in it is forgotten"
    );
}

#[test]
fn downloads_go_to_a_folder_made_on_the_card() {
    let d = tempfile::tempdir().unwrap();
    // The card's folders are shown: "Make a wiki folder here". Then, from the library,
    // "Get a wiki"; the first edition; Download.
    let app = demo::scene(&env_for(d.path()), "folder");
    assert_eq!(run(d.path(), app, "tap 412 1080\ntap 412 1055\nwait 1500\ntap 300 370\ntap 412 625\nwait 1500\nwait 1500\nwait 1500\nkey home\n"), 0);
    let folder = d.path().join("sd/wiki");
    assert_eq!(
        Settings::load(&d.path().join("data")).folder,
        folder.to_string_lossy()
    );
    assert!(Zim::open(&folder.join("wikipedia_en_knots_maxi_2026-10.zim")).is_ok());
    assert!(!d
        .path()
        .join("books/wiki/wikipedia_en_knots_maxi_2026-10.zim")
        .exists());

    // Next time the wikis of both places are in the library, and the reader can be chosen
    // again: the list of storage, Reader, its wiki folder, "Save here".
    let app = WikiApp::from_env(&env_for(d.path()));
    assert_eq!(app.books.len(), 2);
    assert_eq!(app.dir, folder);
    assert_eq!(
        run(
            d.path(),
            app,
            "tap 617 1150\ntap 300 970\ntap 300 167\ntap 300 205\ntap 412 1135\nkey home\n"
        ),
        0
    );
    assert_eq!(Settings::load(&d.path().join("data")).folder, "");
}

#[test]
fn a_folder_that_is_gone_falls_back_to_the_reader() {
    let d = tempfile::tempdir().unwrap();
    let env = env_for(d.path());
    std::fs::create_dir_all(d.path().join("data")).unwrap();
    let s = Settings {
        folder: d.path().join("sd/wiki").to_string_lossy().into_owned(),
        ..Default::default()
    };
    s.save(&d.path().join("data"));
    let app = WikiApp::from_env(&env);
    assert_eq!(app.dir, d.path().join("books/wiki"));
    assert!(app.lib_note.as_deref().unwrap_or("").contains("not there"));
    // The setting is kept for when the card is back.
    assert_eq!(Settings::load(&d.path().join("data")).folder, s.folder);
    std::fs::create_dir_all(d.path().join("sd/wiki")).unwrap();
    assert_eq!(WikiApp::from_env(&env).dir, d.path().join("sd/wiki"));
}

#[test]
fn a_card_formatted_as_exfat_takes_the_large_editions() {
    // On the reader, and on a card formatted as FAT32, the two editions over 4 GB are left
    // out and the list says why; the note points at a card that would hold them.
    let d = tempfile::tempdir().unwrap();
    let mut app = demo::scene(&env_for(d.path()), "sd");
    assert_eq!(app.max_file(), rosie_wiki::store::MAX_FILE);
    app.too_large = 2;
    assert!(
        app.too_large_note()
            .contains("SD card is formatted as FAT32"),
        "{}",
        app.too_large_note()
    );

    let d = tempfile::tempdir().unwrap();
    let mut app = demo::scene(&env_for(d.path()), "sd-exfat");
    assert_eq!(app.dir, d.path().join("sd/wiki"));
    assert_eq!(app.max_file(), u64::MAX);
    // Back on the reader with such a card in: the note says to save to the card.
    app.dir = d.path().join("books/wiki");
    app.too_large = 2;
    assert!(
        app.too_large_note()
            .ends_with("Save downloads to the SD card to get them."),
        "{}",
        app.too_large_note()
    );
}
