use super::*;
use crate::archive::tests::{raw_entry, xz};
use crate::catalog::Format;
use crate::testutil::{sha_hex, FakeTransport};
use rosie_app::rosie_platform::sim::headless_in;
use std::fs;

const URL: &str = "https://example.org/freedict-eng-tst-1.0.stardict.tar.xz";

fn archive() -> Vec<u8> {
    let tmp = tempfile::tempdir().unwrap();
    crate::demo::write_stardict(
        tmp.path(),
        "eng-tst",
        "English-Test",
        &[("house", "Haus"), ("tree", "Baum")],
    )
    .unwrap();
    let mut b = tar::Builder::new(Vec::new());
    for ext in ["ifo", "idx", "dict"] {
        raw_entry(
            &mut b,
            &format!("eng-tst/eng-tst.{ext}"),
            tar::EntryType::Regular,
            None,
            &fs::read(tmp.path().join(format!("eng-tst.{ext}"))).unwrap(),
        );
    }
    raw_entry(
        &mut b,
        "eng-tst/COPYING",
        tar::EntryType::Regular,
        None,
        b"GNU GENERAL PUBLIC LICENSE text\n",
    );
    xz(&b.into_inner().unwrap())
}

fn cat_with(bytes: &[u8], version: u32) -> Catalogue {
    Catalogue {
        format: 1,
        version,
        generated: String::new(),
        dictionaries: vec![Entry {
            id: "freedict-eng-tst".into(),
            name: "English-Test".into(),
            from: "eng".into(),
            to: "deu".into(),
            description: String::new(),
            source: "FreeDict".into(),
            edition: "1.0".into(),
            format: Format::StardictTarXz,
            urls: vec![URL.into()],
            size: bytes.len() as u64,
            sha256: sha_hex(bytes),
            installed_size: 4096,
            words: 2,
            licence: "GPL-2.0-or-later".into(),
            licence_url: "https://www.gnu.org/licenses/old-licenses/gpl-2.0.html".into(),
            attribution: "Test".into(),
            homepage: String::new(),
            sample: "house".into(),
        }],
    }
}

fn app(t: Arc<FakeTransport>, free: u64) -> (tempfile::TempDir, DictApp) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(&tmp.path().join("books"), &tmp.path().join("data"));
    let f: FreeFn = Arc::new(move |_: &Path| Ok(free));
    let mut a = DictApp::with(paths, t, f, false);
    a.cat = cat_with(&archive(), 1);
    (tmp, a)
}

#[test]
fn browse_download_try_a_word_licence_and_remove() {
    let bytes = archive();
    let t = Arc::new(FakeTransport::new().with_file(URL, &bytes));
    let (_tmp, mut a) = app(t.clone(), 10 << 30);
    assert_eq!(a.rows(), 1 + 2, "Installed row + English + German");
    a.apply(Msg::OpenLanguage("deu".into()));
    assert_eq!(a.screen(), &Screen::Language("deu".into()));
    a.apply(Msg::OpenDict("freedict-eng-tst".into()));
    a.apply(Msg::Download("freedict-eng-tst".into()));
    assert!(a.busy());
    a.settle();
    assert!(!a.busy());
    assert!(
        a.notice().unwrap().starts_with("Installed"),
        "{:?}",
        a.notice()
    );
    assert_eq!(a.state_word(&a.cat.dictionaries[0].clone()), "Installed");
    a.apply(Msg::TryWord("freedict-eng-tst".into()));
    assert_eq!(a.query, "house", "prefilled with the sample");
    a.settle();
    match &a.lookup {
        Some(LookupResult::Done(s)) => assert!(s.contains("Haus"), "{s}"),
        _ => panic!("no lookup result"),
    }
    a.query = "trees".into();
    a.apply(Msg::Key(KeyPress::Enter));
    a.settle();
    assert!(
        matches!(&a.lookup, Some(LookupResult::Done(s)) if s.contains("Baum")),
        "stemming falls back to tree"
    );
    a.apply(Msg::Back);
    a.apply(Msg::Licence("freedict-eng-tst".into()));
    let lic = a.licence_text("freedict-eng-tst");
    assert!(
        lic.contains("GNU GPL 2 or later") && lic.contains("GNU GENERAL PUBLIC LICENSE text"),
        "{lic}"
    );
    a.apply(Msg::Back);
    a.apply(Msg::AskRemove("freedict-eng-tst".into()));
    a.apply(Msg::Remove("freedict-eng-tst".into()));
    assert_eq!(a.notice(), Some("Removed."));
    assert!(a.installed.is_empty());
    assert_eq!(a.screen(), &Screen::Detail("freedict-eng-tst".into()));
}

#[test]
fn offline_download_tells_the_user_and_installs_nothing() {
    let t = Arc::new(FakeTransport::new());
    t.fail_with(Some(crate::net::NetError::Offline));
    let (_tmp, mut a) = app(t, 10 << 30);
    a.apply(Msg::OpenDict("freedict-eng-tst".into()));
    a.apply(Msg::Download("freedict-eng-tst".into()));
    a.settle();
    let n = a.notice().unwrap().to_lowercase();
    assert!(n.contains("internet") || n.contains("wi-fi"), "{n}");
    assert!(a.installed.is_empty());
}

#[test]
fn low_storage_refuses_without_a_request() {
    let t = Arc::new(FakeTransport::new().with_file(URL, &archive()));
    let (_tmp, mut a) = app(t.clone(), 1000);
    a.apply(Msg::OpenDict("freedict-eng-tst".into()));
    a.apply(Msg::Download("freedict-eng-tst".into()));
    assert!(!a.busy());
    assert!(
        a.notice().unwrap().contains("Not enough free space"),
        "{:?}",
        a.notice()
    );
    assert_eq!(t.request_count(), 0);
}

#[test]
fn cancel_stops_the_download() {
    let bytes = archive();
    let t = Arc::new(FakeTransport::new().with_file(URL, &bytes));
    let (_tmp, mut a) = app(t, 10 << 30);
    a.apply(Msg::Download("freedict-eng-tst".into()));
    a.apply(Msg::Cancel);
    a.settle();
    // Either it finished before the cancel landed, or it was cancelled cleanly.
    let n = a.notice().unwrap();
    assert!(
        n.starts_with("Cancelled") || n.starts_with("Installed"),
        "{n}"
    );
}

#[test]
fn signed_catalogue_refresh() {
    let keys = tempfile::tempdir().unwrap();
    let (pubf, key) = rosie_update::keygen(keys.path()).unwrap();
    let pubkey = fs::read_to_string(&pubf).unwrap();
    let pubkey = pubkey.lines().last().unwrap().trim().to_string();
    let newer = cat_with(&archive(), 5);
    let pub_dir = tempfile::tempdir().unwrap();
    let file = pub_dir.path().join(refresh::CAT_NAME);
    fs::write(&file, serde_json::to_vec(&newer).unwrap()).unwrap();
    let sig = rosie_update::sign_file(&key, &file).unwrap();
    let base = "https://example.org/rel";
    let t = FakeTransport::new()
        .with_file(
            &format!("{base}/{}", refresh::CAT_NAME),
            &fs::read(&file).unwrap(),
        )
        .with_file(
            &format!("{base}/{}.minisig", refresh::CAT_NAME),
            &fs::read(&sig).unwrap(),
        );
    let data = tempfile::tempdir().unwrap();
    // Newer: taken and saved with its signature.
    let got = refresh_catalogue_with_key(&t, base, data.path(), 1, &pubkey)
        .unwrap()
        .unwrap();
    assert_eq!(got.version, 5);
    assert!(
        data.path().join(refresh::CAT_NAME).exists()
            && data
                .path()
                .join(format!("{}.minisig", refresh::CAT_NAME))
                .exists()
    );
    // Not newer: ignored.
    assert_eq!(
        refresh_catalogue_with_key(&t, base, data.path(), 5, &pubkey).unwrap(),
        None
    );
    // Wrong key: refused with a message.
    let other = tempfile::tempdir().unwrap();
    let (opub, _) = rosie_update::keygen(other.path()).unwrap();
    let okey = fs::read_to_string(opub)
        .unwrap()
        .lines()
        .last()
        .unwrap()
        .trim()
        .to_string();
    assert!(refresh_catalogue_with_key(&t, base, data.path(), 1, &okey).is_err());
    // Not published: quietly up to date.
    let empty = FakeTransport::new();
    assert_eq!(
        refresh_catalogue_with_key(&empty, base, data.path(), 1, &pubkey).unwrap(),
        None
    );
    // A saved copy signed by another key is not trusted at start (the release key is fixed).
    assert_eq!(
        load_catalogue(data.path()).version,
        Catalogue::builtin().version
    );
}

#[test]
fn text_pages_split_long_text() {
    let s = "word ".repeat(1000);
    let p = text_pages(&s);
    assert!(p.len() >= 4, "{}", p.len());
    assert!(p.iter().all(|x| x.chars().count() <= TEXT_PAGE));
    assert_eq!(p.join(" ").split_whitespace().count(), 1000);
    assert!(text_pages("").is_empty());
    assert_eq!(thousands(45661), "45,661");
    assert_eq!(thousands(999), "999");
}

/// Every demo scene renders in the headless sim (no panics, a frame is drawn).
#[test]
fn demo_scenes_render() {
    for scene in [
        "home",
        "language",
        "detail",
        "detail-installed",
        "installed",
        "progress",
        "lookup",
        "licence",
        "nospace",
        "remove",
    ] {
        let root = tempfile::tempdir().unwrap();
        let (p, h) = headless_in(root.path());
        h.borrow_mut().script = vec![vec![]].into();
        let env = AppEnv::from_lookup(|k| match k {
            "ROSIE_SIM_ROOT" => Some(root.path().to_string_lossy().into()),
            "ROSIE_APP_DATA" => Some(root.path().join("data").to_string_lossy().into()),
            _ => None,
        });
        let a = crate::demo::app(&env, scene);
        rosie_app::run_with(a, p, env).unwrap_or_else(|e| panic!("{scene}: {e}"));
    }
}
