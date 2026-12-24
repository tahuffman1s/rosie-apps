//! The reader against files written each way a ZIM file can be laid out and packed.

use rosie_wiki::ui::demo::demo_writer;
use rosie_wiki::zim::{Kind, Zim};
use rosie_wiki::zimw::Pack;

fn written(pack: Pack, old_ns: bool, per_cluster: usize) -> (tempfile::TempDir, Zim) {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("t.zim");
    let mut w = demo_writer();
    w.pack = pack;
    w.old_ns = old_ns;
    w.per_cluster = per_cluster;
    w.write(&path).unwrap();
    let z = Zim::open(&path).unwrap();
    (d, z)
}

#[test]
fn every_layout_reads_the_same() {
    for pack in [Pack::Stored, Pack::Zstd, Pack::Xz] {
        for old_ns in [false, true] {
            for per_cluster in [1, 4, 100] {
                let what = format!("{pack:?} old_ns={old_ns} per_cluster={per_cluster}");
                let (_d, z) = written(pack, old_ns, per_cluster);
                assert_eq!(z.new_namespaces(), !old_ns, "{what}");
                assert_eq!(z.metadata("Title").as_deref(), Some("Coast Wiki"), "{what}");
                assert_eq!(z.article_count(), Some(24), "{what}");
                let main = z.main_page().expect(&what);
                assert_eq!(main.title, "Coast Wiki", "{what}");
                let e = z.lookup("Lighthouse").expect(&what);
                assert!(z.is_article(&e), "{what}");
                let html = String::from_utf8(z.read(&e).unwrap()).unwrap();
                assert!(
                    html.contains("<b>lighthouse</b>") && html.ends_with("</html>"),
                    "{what}"
                );
                // A redirect leads to its article.
                let r = z.lookup("Lighthouses").expect(&what);
                assert!(matches!(r.kind, Kind::Redirect(_)), "{what}");
                let to = z.resolve(r).expect(&what);
                assert_eq!(z.content_path(&to), z.content_path(&e), "{what}");
                // The picture, by the address a page of either layout gives it.
                let base = z.content_path(&e);
                let pic = match rosie_wiki::doc::target(&base, "../I/skerry.png") {
                    rosie_wiki::doc::Target::Page(p, _) => {
                        z.lookup(&p).or_else(|| z.lookup("I/skerry.png"))
                    }
                    _ => None,
                };
                let pic = pic.or_else(|| z.lookup("I/skerry.png")).expect(&what);
                assert!(z.read(&pic).unwrap().starts_with(b"\x89PNG"), "{what}");
                assert!(z.lookup("No_such_page").is_none(), "{what}");
            }
        }
    }
}

#[test]
fn titles_are_found_from_their_first_letters() {
    for old_ns in [false, true] {
        let (_d, z) = written(Pack::Zstd, old_ns, 4);
        let titles = |q: &str| {
            z.suggest(q, 50)
                .into_iter()
                .map(|h| h.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            titles("li"),
            [
                "Lifeboat",
                "Light characteristic",
                "Lighthouse",
                "Lighthouses",
                "Lightship",
                "Limpet"
            ]
        );
        // However it is typed.
        assert_eq!(titles("LIGHTH"), ["Lighthouse", "Lighthouses"]);
        assert_eq!(titles("fresnel l"), ["Fresnel lens"]);
        assert!(titles("zz").is_empty());
        assert!(titles("").is_empty());
        assert_eq!(z.suggest("l", 3).len(), 3);
        // Pictures and metadata are not titles.
        assert!(titles("sk").is_empty() && titles("Ti").iter().all(|t| t == "Tide"));
    }
}

#[test]
fn a_random_entry_is_an_article() {
    let (_d, z) = written(Pack::Zstd, false, 4);
    let mut seen = std::collections::HashSet::new();
    for seed in 1..200u64 {
        let e = z.random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)).unwrap();
        assert!(z.is_article(&e), "{}", e.path);
        seen.insert(e.path);
    }
    assert!(seen.len() > 8, "{seen:?}");
}

#[test]
fn what_is_not_a_zim_file_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("x.zim");
    std::fs::write(&p, b"<html>not found</html>").unwrap();
    assert!(Zim::open(&p).is_err());
    // A file cut short.
    let mut bytes = demo_writer().bytes();
    bytes.truncate(bytes.len() / 2);
    std::fs::write(&p, &bytes).unwrap();
    // Opening may get as far as the header; reading must not panic.
    if let Ok(z) = Zim::open(&p) {
        for path in ["Lighthouse", "Tide", "Main_Page"] {
            let _ = z.lookup(path).map(|e| z.read(&e));
        }
        let _ = z.suggest("l", 10);
    }
}
