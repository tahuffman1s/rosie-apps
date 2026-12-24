use super::*;
use crate::archive::tests::{raw_entry, xz};
use crate::catalog::Format;
use crate::download::DownloadError;
use crate::net::NetError;
use crate::testutil::{free_fn, sha_hex, FakeTransport};
use std::sync::atomic::AtomicBool;

const URL: &str = "https://example.org/freedict-eng-tst-1.0.stardict.tar.xz";

/// A FreeDict-style `.tar.xz`: `<dir>/<dir>.ifo/.idx/.dict` + COPYING, with `words` entries.
fn stardict_tar_xz(words: &[(&str, &str)], extra: &[(&str, &[u8])]) -> Vec<u8> {
    let tmp = tempfile::tempdir().unwrap();
    crate::demo::write_stardict(tmp.path(), "eng-tst", "English-Test FreeDict", words).unwrap();
    let mut b = tar::Builder::new(Vec::new());
    for ext in ["ifo", "idx", "dict"] {
        let data = fs::read(tmp.path().join(format!("eng-tst.{ext}"))).unwrap();
        raw_entry(
            &mut b,
            &format!("eng-tst/eng-tst.{ext}"),
            tar::EntryType::Regular,
            None,
            &data,
        );
    }
    raw_entry(
        &mut b,
        "eng-tst/COPYING",
        tar::EntryType::Regular,
        None,
        b"This dictionary is licensed under the CC BY-SA 4.0.\n",
    );
    for (n, d) in extra {
        raw_entry(&mut b, n, tar::EntryType::Regular, None, d);
    }
    xz(&b.into_inner().unwrap())
}

fn words() -> Vec<(&'static str, &'static str)> {
    vec![
        ("house", "Haus, building for living"),
        ("tree", "a tall plant"),
        ("Apple", "a fruit"),
    ]
}

fn entry_for(bytes: &[u8], edition: &str) -> Entry {
    Entry {
        id: "freedict-eng-tst".into(),
        name: "English-Test FreeDict".into(),
        from: "eng".into(),
        to: "deu".into(),
        description: String::new(),
        source: "FreeDict".into(),
        edition: edition.into(),
        format: Format::StardictTarXz,
        urls: vec![URL.into()],
        size: bytes.len() as u64,
        sha256: sha_hex(bytes),
        installed_size: 4096,
        words: 3,
        licence: "CC-BY-SA-4.0".into(),
        licence_url: "https://creativecommons.org/licenses/by-sa/4.0/".into(),
        attribution: "Test contributors".into(),
        homepage: String::new(),
        sample: "house".into(),
    }
}

struct Env {
    _tmp: tempfile::TempDir,
    paths: Paths,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(&tmp.path().join("books"), &tmp.path().join("app-data"));
    Env { _tmp: tmp, paths }
}

fn run(t: &FakeTransport, p: &Paths, e: &Entry, free: u64) -> Result<Record, InstallError> {
    let mut phases = Vec::new();
    let r = install(
        t,
        p,
        e,
        &free_fn(free),
        &mut |ph, _, _| phases.push(ph),
        &AtomicBool::new(false),
    );
    if r.is_ok() {
        assert!(
            phases.contains(&Phase::Download)
                && phases.contains(&Phase::Unpack)
                && phases.contains(&Phase::Check),
            "{phases:?}"
        );
    }
    r
}

fn lookup(p: &Paths, id: &str, w: &str) -> String {
    let ifo = p.dir(id).join(format!("{id}.ifo"));
    let d = rosie_dict::Dictionary::open(&ifo).unwrap();
    d.lookup(w)
        .unwrap()
        .first()
        .map(|e| e.text.clone())
        .unwrap_or_default()
}

fn nothing_installed(p: &Paths) {
    assert!(
        !p.dir("freedict-eng-tst").exists(),
        "nothing may be installed"
    );
    assert!(
        rosie_dict::find(&p.dicts).is_empty(),
        "the reader must find nothing"
    );
    assert!(
        !p.data.join("staging").join("freedict-eng-tst").exists(),
        "staging cleaned"
    );
}

#[test]
fn installs_with_licence_about_and_record_and_cleans_up() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    let rec = run(&t, p, &e, 10 << 30).unwrap();
    let dir = p.dir(&e.id);
    assert_eq!(rec.words, 3);
    assert_eq!(rec.docs, vec!["COPYING".to_string()]);
    assert!(dir.join("COPYING").exists());
    let about = fs::read_to_string(dir.join(ABOUT)).unwrap();
    assert!(
        about.contains("CC-BY-SA-4.0")
            && about.contains("Test contributors")
            && about.contains(URL),
        "{about}"
    );
    assert_eq!(record(p, &e.id).unwrap(), rec);
    assert!(lookup(p, &e.id, "house").contains("Haus"));
    // The reader finds exactly this dictionary, normalised to the catalogue id.
    assert_eq!(
        rosie_dict::find(&p.dicts),
        vec![dir.join("freedict-eng-tst.ifo")]
    );
    // The download is gone, nothing left in staging.
    assert_eq!(fs::read_dir(p.downloads()).unwrap().count(), 0);
    assert!(fs::read_dir(p.data.join("staging"))
        .map(|r| r.count() == 0)
        .unwrap_or(true));
    let inst = installed(p);
    assert_eq!(inst.len(), 1);
    assert_eq!(inst[0].id(), e.id);
    assert!(
        rec.bytes > 0
            && rec.bytes == dir_size(&dir) - fs::metadata(dir.join(RECORD)).unwrap().len()
    );
}

#[test]
fn update_replaces_the_old_version_atomically() {
    let e0 = env();
    let p = &e0.paths;
    let v1 = stardict_tar_xz(&words(), &[]);
    let t = FakeTransport::new().with_file(URL, &v1);
    run(&t, p, &entry_for(&v1, "1.0"), 10 << 30).unwrap();
    let v2 = stardict_tar_xz(&[("house", "Haus (v2)"), ("garden", "Garten")], &[]);
    t.set_file(URL, &v2);
    let e2 = entry_for(&v2, "2.0");
    let cat = Catalogue {
        format: 1,
        version: 2,
        generated: String::new(),
        dictionaries: vec![e2.clone()],
    };
    assert!(update_available(&record(p, &e2.id).unwrap(), &cat));
    let rec = run(&t, p, &e2, 10 << 30).unwrap();
    assert_eq!(rec.edition, "2.0");
    assert!(lookup(p, &e2.id, "house").contains("v2"));
    assert!(lookup(p, &e2.id, "tree").is_empty(), "old entries are gone");
    assert!(!update_available(&rec, &cat));
    assert_eq!(installed(p).len(), 1);
    assert!(fs::read_dir(p.data.join("trash"))
        .map(|r| r.count() == 0)
        .unwrap_or(true));
}

#[test]
fn checksum_mismatch_installs_nothing() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let mut e = entry_for(&bytes, "1.0");
    e.sha256 = "0".repeat(64);
    let t = FakeTransport::new().with_file(URL, &bytes);
    assert_eq!(
        run(&t, p, &e, 10 << 30),
        Err(InstallError::Download(DownloadError::Checksum))
    );
    nothing_installed(p);
    assert!(!p.downloads().join(e.file_name()).exists());
    assert!(
        !p.downloads()
            .join(format!("{}.part", e.file_name()))
            .exists(),
        "a bad file is not kept"
    );
}

#[test]
fn offline_installs_nothing_and_says_so() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    t.fail_with(Some(NetError::Offline));
    let err = run(&t, p, &e, 10 << 30).unwrap_err();
    assert_eq!(
        err,
        InstallError::Download(DownloadError::Net(NetError::Offline))
    );
    assert!(
        err.message().to_lowercase().contains("wi-fi")
            || err.message().to_lowercase().contains("internet"),
        "{}",
        err.message()
    );
    nothing_installed(p);
}

#[test]
fn interrupted_download_resumes_next_time() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[("eng-tst/README", &[b'x'; 20_000][..])]);
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    t.cut_next(bytes.len() / 2);
    assert!(matches!(
        run(&t, p, &e, 10 << 30),
        Err(InstallError::Download(DownloadError::Net(_)))
    ));
    nothing_installed(p);
    let part = p.downloads().join(format!("{}.part", e.file_name()));
    let have = fs::metadata(&part).unwrap().len();
    assert!(have > 0 && have < bytes.len() as u64);
    assert!(
        space_needed(p, &e) < e.size + e.installed_size + SPACE_MARGIN,
        "the part counts as downloaded"
    );
    run(&t, p, &e, 10 << 30).unwrap();
    assert_eq!(
        t.requests().last().unwrap().1,
        have,
        "the second run asks only for the rest"
    );
    assert!(lookup(p, &e.id, "house").contains("Haus"));
}

#[test]
fn low_storage_refuses_before_any_request() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    let need = e.size + e.installed_size + SPACE_MARGIN;
    let err = run(&t, p, &e, need - 1).unwrap_err();
    assert_eq!(
        err,
        InstallError::NoSpace {
            need,
            have: need - 1
        }
    );
    assert!(err.message().contains("free"), "{}", err.message());
    assert_eq!(t.request_count(), 0);
    nothing_installed(p);
    run(&t, p, &e, need).unwrap();
}

#[test]
fn cancel_keeps_nothing_installed() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    let r = install(
        &t,
        p,
        &e,
        &free_fn(10 << 30),
        &mut |_, _, _| {},
        &AtomicBool::new(true),
    );
    assert_eq!(r, Err(InstallError::Cancelled));
    nothing_installed(p);
}

#[test]
fn a_verified_archive_without_a_dictionary_installs_nothing() {
    let e0 = env();
    let p = &e0.paths;
    let mut b = tar::Builder::new(Vec::new());
    raw_entry(
        &mut b,
        "x/README",
        tar::EntryType::Regular,
        None,
        b"no dictionary here",
    );
    let bytes = xz(&b.into_inner().unwrap());
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    assert!(matches!(
        run(&t, p, &e, 10 << 30),
        Err(InstallError::Unpack(_))
    ));
    nothing_installed(p);
}

#[test]
fn hostile_archive_is_refused_and_writes_nothing_outside() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(
        &words(),
        &[("../../evil.ifo", b"x"), ("/tmp/evil-abs-dict-test", b"x")],
    );
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    assert!(matches!(
        run(&t, p, &e, 10 << 30),
        Err(InstallError::Unpack(_))
    ));
    nothing_installed(p);
    assert!(
        !p.data.join("evil.ifo").exists()
            && !p.dicts.join("evil.ifo").exists()
            && !p.data.parent().unwrap().join("evil.ifo").exists()
    );
    assert!(!Path::new("/tmp/evil-abs-dict-test").exists());
}

#[test]
fn missing_sample_word_fails_the_check_and_drops_the_file() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let mut e = entry_for(&bytes, "1.0");
    e.sample = "zebra".into();
    let t = FakeTransport::new().with_file(URL, &bytes);
    let err = run(&t, p, &e, 10 << 30).unwrap_err();
    assert!(matches!(err, InstallError::Check(_)), "{err:?}");
    nothing_installed(p);
    assert!(!p.downloads().join(e.file_name()).exists());
}

#[test]
fn remove_ours_and_hand_added_and_refuses_bad_names() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let e = entry_for(&bytes, "1.0");
    let t = FakeTransport::new().with_file(URL, &bytes);
    run(&t, p, &e, 10 << 30).unwrap();
    // A dictionary added by hand, and a loose one.
    crate::demo::write_stardict(&p.dicts.join("mine"), "mine", "Mine", &[("a", "b")]).unwrap();
    crate::demo::write_stardict(&p.dicts, "loose", "Loose", &[("a", "b")]).unwrap();
    let ids: Vec<String> = installed(p).iter().map(|i| i.id()).collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert!(installed(p)
        .iter()
        .any(|i| i.record.is_none() && i.dir == p.dicts.join("mine")));
    assert!(remove(p, "mine", false).is_err(), "not ours without `any`");
    remove(p, "mine", true).unwrap();
    assert!(!p.dicts.join("mine").exists());
    for bad in ["", "..", "../x", "a/b", ".hidden"] {
        assert!(remove(p, bad, true).is_err(), "{bad:?}");
    }
    remove(p, &e.id, false).unwrap();
    assert!(!p.dir(&e.id).exists());
    remove(p, &e.id, false).unwrap(); // already gone: fine
    assert!(p.dicts.join("loose.ifo").exists(), "loose files untouched");
}

#[test]
fn cleanup_clears_leftovers_but_keeps_resumable_downloads() {
    let e0 = env();
    let p = &e0.paths;
    let bytes = stardict_tar_xz(&words(), &[]);
    let e = entry_for(&bytes, "1.0");
    let cat = Catalogue {
        format: 1,
        version: 1,
        generated: String::new(),
        dictionaries: vec![e.clone()],
    };
    fs::create_dir_all(p.data.join("staging/freedict-eng-tst")).unwrap();
    fs::create_dir_all(p.data.join("trash/x-0")).unwrap();
    fs::create_dir_all(p.dicts.join(".freedict-eng-tst.tmp")).unwrap();
    fs::create_dir_all(p.downloads()).unwrap();
    fs::write(
        p.downloads().join(format!("{}.part", e.file_name())),
        b"abc",
    )
    .unwrap();
    fs::write(p.downloads().join("old-thing-0.1.tar.xz.part"), b"abc").unwrap();
    cleanup(p, &cat);
    assert!(!p.data.join("staging").exists() && !p.data.join("trash").exists());
    assert!(!p.dicts.join(".freedict-eng-tst.tmp").exists());
    assert!(p
        .downloads()
        .join(format!("{}.part", e.file_name()))
        .exists());
    assert!(!p.downloads().join("old-thing-0.1.tar.xz.part").exists());
}

#[test]
fn sizes_format() {
    assert_eq!(fmt_size(999), "999 B");
    assert_eq!(fmt_size(2_101_872), "2.1 MB");
    assert_eq!(fmt_size(36_436_044), "36 MB");
    assert_eq!(fmt_size(5_200_000_000), "5.20 GB");
}
