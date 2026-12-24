//! The worker with an injected transport: searches, rulings, pictures and their cache.

use std::sync::Arc;
use std::time::Duration;

use rosie_mtg::net::{decode_jpeg, Done, Job, NetError, Transport, Worker};
use rosie_mtg::ui::demo::{fixture_dir, FixtureTransport};

fn one(w: &Worker, job: Job) -> Done {
    w.request(job);
    assert!(w.busy());
    let mut d = w.poll(Some(Duration::from_secs(20)));
    assert_eq!(d.len(), 1);
    assert!(!w.busy());
    d.remove(0)
}

fn worker(offline: bool) -> Worker {
    Worker::new(Arc::new(FixtureTransport { offline }))
}

#[test]
fn search_finds_sorts_and_takes_404_as_nothing() {
    let w = worker(false);
    match one(&w, Job::Search("lightning bolt".into())) {
        Done::Search(q, Ok(f)) => {
            assert_eq!(q, "lightning bolt");
            assert_eq!(f.cards[0].name(), "Lightning Bolt");
        }
        o => panic!("{o:?}"),
    }
    match one(&w, Job::Search("zzzz".into())) {
        Done::Search(_, Ok(f)) => assert!(f.cards.is_empty()),
        o => panic!("{o:?}"),
    }
    match one(&worker(true), Job::Search("bolt".into())) {
        Done::Search(_, Err(e)) => assert_eq!(e, NetError::Offline),
        o => panic!("{o:?}"),
    }
}

#[test]
fn rulings_need_a_real_id() {
    let w = worker(false);
    assert!(
        matches!(one(&w, Job::Rulings("00000004-0000-4000-8000-000000000004".into())), Done::Rulings(_, Ok(r)) if r.len() == 3)
    );
    assert!(matches!(
        one(&w, Job::Rulings("../../sets".into())),
        Done::Rulings(_, Err(NetError::Bad))
    ));
}

#[test]
fn picture_is_decoded_kept_and_read_back_offline() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("img/a-0.jpg");
    let job = || Job::Image {
        url: "https://cards.scryfall.io/large/front/0/0/4.jpg".into(),
        file: file.clone(),
    };
    match one(&worker(false), job()) {
        Done::Image(_, Ok(img)) => assert_eq!(
            (img.width, img.height, img.pixels.len()),
            (672, 936, 672 * 936)
        ),
        o => panic!("{o:?}"),
    }
    assert!(file.exists());
    assert!(
        matches!(one(&worker(true), job()), Done::Image(_, Ok(_))),
        "the kept file needs no network"
    );
    let other = Job::Image {
        url: "https://cards.scryfall.io/large/front/0/0/5.jpg".into(),
        file: d.path().join("img/b-0.jpg"),
    };
    assert!(matches!(
        one(&worker(true), other),
        Done::Image(_, Err(NetError::Offline))
    ));
    let plain = Job::Image {
        url: "http://cards.scryfall.io/x.jpg".into(),
        file: d.path().join("img/c-0.jpg"),
    };
    assert!(
        matches!(
            one(&worker(false), plain),
            Done::Image(_, Err(NetError::Bad))
        ),
        "https only"
    );
}

#[test]
fn junk_is_not_a_picture() {
    assert!(decode_jpeg(b"not a jpeg").is_none());
    assert!(decode_jpeg(&std::fs::read(fixture_dir().join("card.jpg")).unwrap()).is_some());
}

struct Big;
impl Transport for Big {
    fn get(&self, _: &str, _: usize) -> Result<Vec<u8>, NetError> {
        Err(NetError::Http {
            status: 429,
            details: None,
        })
    }
}

#[test]
fn errors_have_words() {
    match one(&Worker::new(Arc::new(Big)), Job::Search("x".into())) {
        Done::Search(_, Err(e)) => assert!(e.message().contains("too many requests")),
        o => panic!("{o:?}"),
    }
}
