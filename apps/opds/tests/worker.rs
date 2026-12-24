//! The worker with the fixture transport: catalogs, search, covers and downloads.

use std::sync::Arc;

use rosie_opds::net::NetError;
use rosie_opds::opds::{Format, Search};
use rosie_opds::ui::demo::{fixture_login, fixture_search, run_job, BOOK_BYTES, ROOT};
use rosie_opds::worker::{Done, Job, Login, Progress};

fn feed(
    offline: bool,
    urls: &[&str],
    login: Login,
) -> Result<rosie_opds::worker::Opened, NetError> {
    match run_job(
        offline,
        Job::Feed {
            tag: 7,
            urls: urls.iter().map(|u| u.to_string()).collect(),
            login,
        },
    ) {
        Done::Feed(7, r) => r,
        o => panic!("{o:?}"),
    }
}

#[test]
fn a_catalog_opens_and_its_shelves_lead_on() {
    let root = feed(false, &[ROOT], fixture_login(false)).unwrap();
    assert_eq!(root.feed.title, "Harbour Library");
    assert_eq!(root.feed.entries.len(), 6);
    assert!(root.feed.entries.iter().all(|e| !e.is_book()));
    assert_eq!(root.feed.search, Some(fixture_search()));
    let new = feed(
        false,
        &[root.feed.entries[0].nav.as_deref().unwrap()],
        fixture_login(false),
    )
    .unwrap();
    assert_eq!(new.feed.entries.len(), 8);
    let b = &new.feed.entries[0];
    assert_eq!(
        b.files.iter().map(|f| f.format).collect::<Vec<_>>(),
        [Format::Epub, Format::Mobi, Format::Pdf]
    );
    let part2 = feed(
        false,
        &[new.feed.next.as_deref().unwrap()],
        fixture_login(false),
    )
    .unwrap();
    assert_eq!(part2.feed.next, None);
    assert!(part2.feed.entries.last().unwrap().locked);
}

#[test]
fn the_first_address_that_is_a_catalog_wins() {
    // https has only a web page, as when the catalog is at another path: the error says so.
    assert_eq!(
        feed(
            false,
            &["https://example.org/", "http://example.org/"],
            Login::default()
        ),
        Err(NetError::NotCatalog)
    );
    let ok = feed(
        false,
        &["https://books.example/nothing", ROOT],
        Login::default(),
    )
    .unwrap();
    assert_eq!(ok.url, ROOT);
    assert_eq!(
        feed(true, &[ROOT], Login::default()),
        Err(NetError::Offline)
    );
}

#[test]
fn a_shelf_for_members_needs_the_login() {
    let private = format!("{ROOT}/private");
    assert_eq!(
        feed(false, &[&private], fixture_login(false)),
        Err(NetError::Login)
    );
    assert!(feed(false, &[&private], fixture_login(true)).is_ok());
    // The login of another catalog is not sent here.
    let mut other = fixture_login(true);
    other.catalog = "https://elsewhere.example/opds".into();
    assert_eq!(feed(false, &[&private], other), Err(NetError::Login));
}

#[test]
fn search_goes_through_the_description() {
    let find = |terms: &str| match run_job(
        false,
        Job::Search {
            tag: 1,
            search: fixture_search(),
            terms: terms.into(),
            login: fixture_login(false),
        },
    ) {
        Done::Feed(1, r) => r,
        o => panic!("{o:?}"),
    };
    let hit = find("White Whale").unwrap();
    assert_eq!(
        hit.url,
        "https://books.example/opds/search?q=White%20Whale&page=1"
    );
    assert_eq!(hit.feed.entries.len(), 2);
    assert!(find("zeppelin").unwrap().feed.entries.is_empty());
    let direct = Search::Template("https://books.example/opds/search?q={searchTerms}".into());
    assert!(matches!(
        run_job(
            false,
            Job::Search {
                tag: 2,
                search: direct,
                terms: "whale".into(),
                login: Login::default()
            }
        ),
        Done::Feed(2, Ok(_))
    ));
}

#[test]
fn a_cover_is_decoded_and_junk_is_not() {
    match run_job(
        false,
        Job::Cover {
            url: "https://books.example/covers/101.png".into(),
            login: fixture_login(false),
        },
    ) {
        Done::Cover(_, Some(img)) => assert_eq!(
            (img.width, img.height, img.pixels.len()),
            (300, 450, 300 * 450)
        ),
        o => panic!("{o:?}"),
    }
    assert!(matches!(
        run_job(
            false,
            Job::Cover {
                url: ROOT.into(),
                login: Login::default()
            }
        ),
        Done::Cover(_, None)
    ));
    assert!(rosie_opds::worker::decode_picture(b"GIF89a").is_none());
}

#[test]
fn a_download_lands_under_its_name_and_never_overwrites() {
    let d = tempfile::tempdir().unwrap();
    let get = |url: &str| {
        let progress = Arc::new(Progress::default());
        let job = Job::Download {
            tag: 3,
            url: url.into(),
            login: fixture_login(false),
            dir: d.path().join("OPDS"),
            stem: "Typhoon - Joseph Conrad".into(),
            format: Format::Epub,
            progress: progress.clone(),
        };
        match run_job(false, job) {
            Done::Download(3, r) => (r, progress),
            o => panic!("{o:?}"),
        }
    };
    let (first, progress) = get("https://books.example/get/104.epub");
    let first = first.unwrap();
    assert_eq!(first, d.path().join("OPDS/Typhoon - Joseph Conrad.epub"));
    assert!(std::fs::read(&first).unwrap().starts_with(BOOK_BYTES));
    assert_eq!(Some(progress.got()), progress.total());
    assert_eq!(
        get("https://books.example/get/104.epub").0.unwrap(),
        d.path().join("OPDS/Typhoon - Joseph Conrad (2).epub")
    );
    // A failed download leaves nothing behind.
    assert_eq!(
        get("https://books.example/missing.epub").0,
        Err(NetError::Http(404))
    );
    let left: Vec<_> = std::fs::read_dir(d.path().join("OPDS"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
}

#[test]
fn a_stopped_download_is_removed() {
    let d = tempfile::tempdir().unwrap();
    let progress = Arc::new(Progress::default());
    progress.cancel();
    let job = Job::Download {
        tag: 4,
        url: "https://books.example/get/104.epub".into(),
        login: Login::default(),
        dir: d.path().to_path_buf(),
        stem: "x".into(),
        format: Format::Epub,
        progress,
    };
    assert!(matches!(
        run_job(false, job),
        Done::Download(4, Err(NetError::Cancelled))
    ));
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
}
