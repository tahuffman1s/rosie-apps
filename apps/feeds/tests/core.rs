//! Feed parsing, discovery and fetching on the made-up fixture sites (no network).

use rosie_feeds::discover::{discover, DiscoverError, Source};
use rosie_feeds::feed::{self, Format};
use rosie_feeds::html;
use rosie_feeds::net::NetError;
use rosie_feeds::text::decode;
use rosie_feeds::ui::demo::{fixture_dir, FixtureTransport, DEMO_NOW, ETAG, FEEDS};
use rosie_feeds::worker::{fetch_article, fetch_feed, FeedReq, FetchError, Update};

fn parsed(i: usize) -> feed::ParsedFeed {
    let (file, url, ctype) = FEEDS[i];
    let bytes = std::fs::read(fixture_dir().join(file)).unwrap();
    feed::parse(&decode(&bytes, ctype), url).unwrap()
}

fn transport() -> FixtureTransport {
    FixtureTransport::new(fixture_dir())
}

#[test]
fn rss_fixture() {
    let f = parsed(0);
    assert_eq!(f.format, Format::Rss);
    assert_eq!(f.title, "The Paper Lantern");
    assert_eq!(f.site_url, "https://lantern.example/");
    assert_eq!(f.entries.len(), 7);
    let e = &f.entries[0];
    assert_eq!(e.title, "A screen that waits");
    assert_eq!(e.author, "Ines Okafor");
    assert_eq!(e.published, Some(1_797_012_300)); // Fri, 11 Dec 2026 18:05:00 +0000
                                                  // content:encoded wins over the short description.
    assert!(
        e.html.contains("<h2>What stillness buys</h2>"),
        "{}",
        e.html
    );
    // A relative link is resolved against the feed's address; the guid is kept as the id.
    assert_eq!(
        f.entries[1].url,
        "https://lantern.example/2026/12/the-case-for-page-turns"
    );
    assert_eq!(f.entries[1].id, "lantern-0142");
    assert_eq!(
        f.entries[3].title,
        "Wi-Fi off by default & other small mercies"
    );
    assert_eq!(
        f.entries[4].title,
        "Reader mail: \u{201c}Is ghosting a defect?\u{201d}"
    );
    // +0100 zone.
    assert_eq!(f.entries[2].published, Some(1_796_562_000));
}

#[test]
fn atom_fixture() {
    let f = parsed(1);
    assert_eq!(f.format, Format::Atom);
    assert_eq!(f.title, "The Paper Lantern: short notes");
    assert_eq!(f.site_url, "https://lantern.example/notes/");
    assert_eq!(f.entries.len(), 4);
    // xml:base, the alternate link (not the replies one), xhtml content.
    assert_eq!(f.entries[0].url, "https://lantern.example/notes/88");
    assert_eq!(html::to_text(&f.entries[0].html), "Forty pixels of margin on a ten-inch page is the least that looks intended. Less, and the text seems to lean on the bezel.");
    // An html title loses its tags; the feed's author is the default.
    assert_eq!(f.entries[1].title, "A quiet week");
    assert_eq!(f.entries[1].author, "Ines Okafor");
    assert_eq!(f.entries[2].author, "Tom\u{e1}s Varga");
    assert_eq!(
        html::to_text(&f.entries[2].html),
        "Still at 38%. I have stopped checking."
    );
    assert_eq!(
        html::to_text(&f.entries[3].html),
        "Plain text & nothing else."
    );
    assert_eq!(f.entries[3].url, "");
}

#[test]
fn json_fixture() {
    let f = parsed(2);
    assert_eq!(f.format, Format::Json);
    assert_eq!(f.title, "Tidewater Workshop");
    assert_eq!(f.entries.len(), 4);
    assert_eq!(f.entries[0].author, "Aroha Ngata");
    assert_eq!(f.entries[1].author, "Piotr Wolak");
    // content_text keeps its paragraphs.
    assert_eq!(html::to_blocks(&f.entries[1].html).len(), 2);
    assert_eq!(
        html::to_text(&f.entries[2].html),
        "A short list, learned the slow way."
    );
    // No title: one is made from the text.
    assert!(
        f.entries[3].title.starts_with("Workshop closed"),
        "{}",
        f.entries[3].title
    );
    assert!(f.entries[3].published.is_some());
}

#[test]
fn latin1_rdf_fixture() {
    let f = parsed(3);
    assert_eq!(f.format, Format::Rss);
    assert_eq!(f.title, "Almanach du Caf\u{e9} M\u{fc}ller");
    assert_eq!(f.entries.len(), 2);
    assert_eq!(
        f.entries[0].title,
        "Le march\u{e9} de No\u{eb}l ouvre \u{e0} 17 h"
    );
    assert_eq!(f.entries[0].author, "Zo\u{eb} Fabre");
    assert_eq!(
        html::to_text(&f.entries[0].html),
        "Vin chaud, ch\u{e2}taignes grill\u{e9}es & chorale: tout le monde est invit\u{e9}."
    );
    assert!(html::to_text(&f.entries[1].html).contains("jusqu'\u{e0} midi"));
    assert_eq!(f.entries[0].published, Some(1_796_914_800));
}

#[test]
fn a_page_is_not_a_feed() {
    let bytes = std::fs::read(fixture_dir().join("lantern-home.html")).unwrap();
    assert!(feed::parse(&decode(&bytes, "text/html"), "https://lantern.example/").is_err());
}

#[test]
fn discover_finds_the_feeds_a_site_names() {
    let t = transport();
    let calls = t.calls();
    let found = discover(&t, "lantern.example", &|_| {}).unwrap();
    let urls: Vec<&str> = found.iter().map(|f| f.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://lantern.example/feed.xml",
            "https://lantern.example/notes/atom.xml"
        ]
    );
    assert!(found.iter().all(|f| f.source == Source::LinkTag));
    assert_eq!(found[0].title(), "The Paper Lantern");
    assert_eq!(found[0].feed.entries.len(), 7);
    assert_eq!(found[0].etag.as_deref(), Some(ETAG));
    // The page, then each feed once: the footer's link to the same feed is not fetched again,
    // and nothing is guessed when the site names its feeds.
    assert_eq!(
        calls.lock().unwrap().len(),
        3,
        "{:?}",
        calls.lock().unwrap()
    );
}

#[test]
fn discover_takes_a_feed_address_as_it_is() {
    let t = transport();
    let calls = t.calls();
    let found = discover(&t, "https://tidewater.example/feed.json", &|_| {}).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source, Source::Direct);
    assert_eq!(found[0].title(), "Tidewater Workshop");
    assert_eq!(calls.lock().unwrap().len(), 1);
}

#[test]
fn discover_reports_progress() {
    let t = transport();
    let said = std::sync::Mutex::new(Vec::new());
    discover(&t, "lantern.example", &|s| said.lock().unwrap().push(s)).unwrap();
    assert!(!said.lock().unwrap().is_empty());
}

#[test]
fn discover_on_a_site_without_feeds_finds_nothing() {
    let t = transport();
    let calls = t.calls();
    let found = discover(&t, "nofeeds.example", &|_| {}).unwrap();
    assert!(found.is_empty());
    // It tried the usual addresses, a bounded number of them.
    let n = calls.lock().unwrap().len();
    assert!(n > 1 && n <= 1 + rosie_feeds::discover::MAX_GUESSES, "{n}");
}

#[test]
fn discover_errors() {
    let t = transport();
    assert_eq!(
        discover(&t, "tech news", &|_| {}),
        Err(DiscoverError::BadAddress)
    );
    assert_eq!(
        discover(&t, "unknown.example", &|_| {}),
        Err(DiscoverError::Net(NetError::Offline))
    );
}

#[test]
fn an_unchanged_feed_is_not_downloaded_again() {
    let t = transport();
    let now = || DEMO_NOW;
    let mut req = FeedReq {
        id: 1,
        url: FEEDS[0].1.into(),
        etag: None,
        last_modified: None,
    };
    let Ok(Update::Parsed { feed, etag, .. }) = fetch_feed(&t, &now, &req) else {
        panic!("expected a feed")
    };
    assert_eq!(feed.entries.len(), 7);
    req.etag = etag;
    assert!(matches!(
        fetch_feed(&t, &now, &req),
        Ok(Update::NotModified)
    ));
}

#[test]
fn fetch_errors() {
    let t = transport();
    let now = || DEMO_NOW;
    let req = |url: &str| FeedReq {
        id: 1,
        url: url.into(),
        etag: None,
        last_modified: None,
    };
    assert!(matches!(
        fetch_feed(&t, &now, &req("https://lantern.example/")),
        Err(FetchError::NotAFeed)
    ));
    assert!(matches!(
        fetch_feed(&t, &now, &req("https://lantern.example/gone.xml")),
        Err(FetchError::Net(NetError::Http(404)))
    ));
    // With the clock unset a secure connection cannot work, so it is not tried.
    let calls = t.calls();
    let before = calls.lock().unwrap().len();
    assert!(matches!(
        fetch_feed(&t, &|| 0, &req(FEEDS[0].1)),
        Err(FetchError::Net(NetError::ClockNotSet))
    ));
    assert_eq!(calls.lock().unwrap().len(), before);
}

#[test]
fn full_text_is_the_article_without_the_page_around_it() {
    let t = transport();
    let body = fetch_article(
        &t,
        &|| DEMO_NOW,
        "https://lantern.example/2026/12/the-case-for-page-turns",
    )
    .unwrap();
    let text = html::to_text(&body);
    assert!(
        text.contains("Scrolling asks you to keep your place."),
        "{text}"
    );
    assert!(text.contains("Split that block at a line if it is long"));
    for junk in [
        "Popular", "Sign in", "Privacy", "Archive", "not text", "font:",
    ] {
        assert!(!text.contains(junk), "{junk} in {text}");
    }
    assert!(body.contains("<h2>Pages are a promise</h2>"), "{body}");
    assert!(matches!(
        fetch_article(&t, &|| DEMO_NOW, "https://nofeeds.example/"),
        Err(FetchError::NoText)
    ));
}
