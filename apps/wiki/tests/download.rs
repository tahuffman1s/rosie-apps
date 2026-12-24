//! Getting the list and a file, against the fixture transport.

use std::path::Path;

use rosie_wiki::catalog::Edition;
use rosie_wiki::net::NetError;
use rosie_wiki::store::MAX_FILE;
use rosie_wiki::ui::demo::{fixture_dir, FixtureTransport, SMALL_URL};
use rosie_wiki::worker::{download, editions, part_path, sources, Progress, SPARE};
use rosie_wiki::zim::Zim;

const ROOMY: u64 = 1 << 40;

fn small(t: &FixtureTransport) -> Edition {
    let list = editions(t, "eng", "wikipedia").unwrap();
    list.into_iter().find(|e| e.url == SMALL_URL).unwrap()
}

fn get(
    t: &FixtureTransport,
    e: &Edition,
    dir: &Path,
    free: u64,
) -> Result<std::path::PathBuf, NetError> {
    download(t, e, dir, MAX_FILE, &|_| free, &Progress::default())
}

fn asked(t: &FixtureTransport) -> Vec<String> {
    t.calls()
        .lock()
        .unwrap()
        .iter()
        .filter(|u| u.contains(".zim") && !u.ends_with(".sha256"))
        .cloned()
        .collect()
}

#[test]
fn the_list_comes_smallest_first() {
    let t = FixtureTransport::new(fixture_dir());
    let list = editions(&t, "eng", "wikipedia").unwrap();
    assert_eq!(list.len(), 10);
    assert!(list.windows(2).all(|w| w[0].size <= w[1].size));
    assert_eq!(list[0].url, SMALL_URL);
    assert_eq!(list[0].size, t.file.len() as u64);
    assert_eq!(list.iter().filter(|e| !e.fits_storage()).count(), 2);
    // Nothing in another language; no connection.
    assert!(editions(&t, "fra", "wikipedia").unwrap().is_empty());
    let off = FixtureTransport::new(fixture_dir()).failing(NetError::Offline);
    assert_eq!(editions(&off, "eng", "wikipedia"), Err(NetError::Offline));
}

#[test]
fn a_file_is_downloaded_checked_and_named() {
    let d = tempfile::tempdir().unwrap();
    let t = FixtureTransport::new(fixture_dir());
    let e = small(&t);
    let p = Progress::default();
    let path = download(&t, &e, d.path(), MAX_FILE, &|_| ROOMY, &p).unwrap();
    assert_eq!(path, d.path().join("wikipedia_en_knots_maxi_2026-10.zim"));
    assert_eq!(std::fs::read(&path).unwrap(), t.file);
    assert!(!part_path(d.path(), &e).exists());
    assert_eq!(
        (p.got(), p.total()),
        (t.file.len() as u64, t.file.len() as u64)
    );
    assert!(p.checking());
    assert_eq!(
        Zim::open(&path).unwrap().metadata("Title").as_deref(),
        Some("Coast Wiki")
    );
}

#[test]
fn the_size_in_the_list_is_only_a_guide() {
    // Kiwix rounds the sizes of its list up to whole kilobytes.
    let d = tempfile::tempdir().unwrap();
    let t = FixtureTransport::new(fixture_dir());
    let mut e = small(&t);
    e.size = e.size.div_ceil(1024) * 1024 + 1024;
    assert_eq!(
        std::fs::read(get(&t, &e, d.path(), ROOMY).unwrap()).unwrap(),
        t.file
    );
}

#[test]
fn a_connection_that_keeps_breaking_is_taken_up_again() {
    let d = tempfile::tempdir().unwrap();
    let mut t = FixtureTransport::new(fixture_dir());
    t.cut = Some(t.file.len() / 4 + 1);
    let e = small(&t);
    assert_eq!(
        std::fs::read(get(&t, &e, d.path(), ROOMY).unwrap()).unwrap(),
        t.file
    );
    let asked = asked(&t);
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert!(
        asked[1].ends_with(&format!(" from {}", t.file.len() / 4 + 1)),
        "{asked:?}"
    );
    // One that brings nothing at all is an error, and what there is stays.
    let d = tempfile::tempdir().unwrap();
    std::fs::write(part_path(d.path(), &e), &t.file[..500]).unwrap();
    t.cut = Some(0);
    assert!(matches!(
        get(&t, &e, d.path(), ROOMY),
        Err(NetError::Offline | NetError::Other(_) | NetError::Timeout)
    ));
    assert_eq!(
        std::fs::read(part_path(d.path(), &e)).unwrap(),
        &t.file[..500]
    );
}

#[test]
fn a_stopped_download_goes_on_where_it_was() {
    let d = tempfile::tempdir().unwrap();
    let t = FixtureTransport::new(fixture_dir());
    let e = small(&t);
    // Stopped before it began: nothing is asked for.
    let p = Progress::default();
    p.cancel();
    assert_eq!(
        download(&t, &e, d.path(), MAX_FILE, &|_| ROOMY, &p),
        Err(NetError::Cancelled)
    );
    assert!(!d.path().join(e.file_name()).exists());
    // A part from last time.
    std::fs::write(part_path(d.path(), &e), &t.file[..3000]).unwrap();
    let path = get(&t, &e, d.path(), ROOMY).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), t.file);
    assert!(asked(&t).last().unwrap().ends_with(" from 3000"));
}

#[test]
fn a_server_without_ranges_sends_it_all_again() {
    let d = tempfile::tempdir().unwrap();
    let mut t = FixtureTransport::new(fixture_dir());
    t.no_range = true;
    let e = small(&t);
    std::fs::write(part_path(d.path(), &e), &t.file[..3000]).unwrap();
    assert_eq!(
        std::fs::read(get(&t, &e, d.path(), ROOMY).unwrap()).unwrap(),
        t.file
    );
}

#[test]
fn a_damaged_file_is_thrown_away() {
    let d = tempfile::tempdir().unwrap();
    let mut t = FixtureTransport::new(fixture_dir());
    let e = small(&t);
    // The checksum does not match.
    t.sha = Some(format!("{}  x.zim\n", "0".repeat(64)));
    assert_eq!(get(&t, &e, d.path(), ROOMY), Err(NetError::Damaged));
    assert!(!part_path(d.path(), &e).exists() && !d.path().join(e.file_name()).exists());
    // A part that is not of this file: found out by the checksum.
    let t = FixtureTransport::new(fixture_dir());
    let mut junk = t.file.clone();
    junk[..2000].fill(7);
    std::fs::write(part_path(d.path(), &e), &junk[..2000]).unwrap();
    assert_eq!(get(&t, &e, d.path(), ROOMY), Err(NetError::Damaged));
    assert!(!part_path(d.path(), &e).exists());
    // And one longer than the file.
    junk.extend_from_slice(&[1; 100]);
    std::fs::write(part_path(d.path(), &e), &junk).unwrap();
    assert_eq!(get(&t, &e, d.path(), ROOMY), Err(NetError::Damaged));
    assert!(!part_path(d.path(), &e).exists());
    // After which it downloads cleanly.
    assert!(get(&t, &e, d.path(), ROOMY).is_ok());
}

#[test]
fn without_a_checksum_the_file_itself_is_looked_at() {
    let d = tempfile::tempdir().unwrap();
    let mut t = FixtureTransport::new(fixture_dir());
    t.sha = None;
    let e = small(&t);
    assert!(get(&t, &e, d.path(), ROOMY).is_ok());
    // Not a ZIM file.
    let d = tempfile::tempdir().unwrap();
    t.file = b"<html>moved</html>".to_vec();
    assert_eq!(get(&t, &e, d.path(), ROOMY), Err(NetError::Damaged));
}

#[test]
fn no_room_is_said_before_anything_is_fetched() {
    let d = tempfile::tempdir().unwrap();
    let t = FixtureTransport::new(fixture_dir());
    let e = small(&t);
    let Err(NetError::NoSpace(short, free)) = get(&t, &e, d.path(), 1000) else {
        panic!("expected no room")
    };
    assert_eq!((short, free), (e.size + SPARE - 1000, 1000));
    assert!(asked(&t).is_empty());
    // What is there already counts.
    std::fs::write(part_path(d.path(), &e), &t.file[..e.size as usize - 10]).unwrap();
    assert!(get(&t, &e, d.path(), SPARE + 10).is_ok());
    // Larger than the storage can hold in one file.
    let big = Edition { size: 5 << 30, ..e };
    assert_eq!(get(&t, &big, d.path(), ROOMY), Err(NetError::TooLarge));
    assert!(!big.fits_storage() && big.fits(u64::MAX));
    // Storage without that limit (a card formatted as exFAT) is only asked for room.
    assert!(matches!(
        download(
            &t,
            &big,
            d.path(),
            u64::MAX,
            &|_| 1 << 30,
            &Progress::default()
        ),
        Err(NetError::NoSpace(..))
    ));
}

#[test]
fn kiwixs_own_mirror_is_asked_when_the_first_address_fails() {
    assert_eq!(
        sources(SMALL_URL),
        [
            SMALL_URL.to_string(),
            "https://mirror.download.kiwix.org/zim/wikipedia/wikipedia_en_knots_maxi_2026-10.zim"
                .to_string()
        ]
    );
    assert_eq!(
        sources("https://example.org/a.zim"),
        ["https://example.org/a.zim"]
    );
    let d = tempfile::tempdir().unwrap();
    let mut t = FixtureTransport::new(fixture_dir());
    t.lb_down = true;
    let e = small(&t);
    assert_eq!(
        std::fs::read(get(&t, &e, d.path(), ROOMY).unwrap()).unwrap(),
        t.file
    );
    let tried = asked(&t);
    assert!(
        tried[0].starts_with("https://lb.") && tried[1].starts_with("https://mirror."),
        "{tried:?}"
    );
    // Without a connection no second address is tried.
    let off = FixtureTransport::new(fixture_dir()).failing(NetError::Offline);
    assert_eq!(get(&off, &e, d.path(), ROOMY), Err(NetError::Offline));
    assert_eq!(asked(&off).len(), 1);
}
