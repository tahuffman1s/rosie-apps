//! Seeded scenes for simulator screenshots (`DICTIONARIES_DEMO=<scene>`), no network:
//! `home`, `language`, `detail`, `installed`, `progress`, `lookup`, `licence`, `nospace`,
//! `offline`, `remove`. Also the tiny StarDict writer the tests use.

use crate::app::{DictApp, FreeFn, Msg};
use crate::install::{self, Paths, Record};
use crate::net::{NetError, Response, Transport};
use rosie_app::AppEnv;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

/// A transport with no network.
pub struct NoNet;

impl Transport for NoNet {
    fn get(&self, _url: &str, _from: u64) -> Result<Response, NetError> {
        Err(NetError::Offline)
    }
}

/// Writes `<dir>/<base>.ifo/.idx/.dict` (plain, `sametypesequence=m`) with `entries`
/// (headword, article), sorted as StarDict wants.
pub fn write_stardict(
    dir: &Path,
    base: &str,
    bookname: &str,
    entries: &[(&str, &str)],
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut v: Vec<(&str, &str)> = entries.to_vec();
    v.sort_by(|a, b| crate::unpack::stardict_cmp(a.0.as_bytes(), b.0.as_bytes()));
    let (mut idx, mut dict) = (Vec::new(), Vec::new());
    for (w, a) in &v {
        idx.extend_from_slice(w.as_bytes());
        idx.push(0);
        idx.extend_from_slice(&(dict.len() as u32).to_be_bytes());
        idx.extend_from_slice(&(a.len() as u32).to_be_bytes());
        dict.extend_from_slice(a.as_bytes());
    }
    fs::write(dir.join(format!("{base}.idx")), &idx)?;
    fs::write(dir.join(format!("{base}.dict")), &dict)?;
    fs::write(
        dir.join(format!("{base}.ifo")),
        format!("StarDict's dict ifo file\nversion=2.4.2\nbookname={bookname}\nwordcount={}\nidxfilesize={}\nsametypesequence=m\n", v.len(), idx.len()),
    )
}

const SAMPLE: &[(&str, &str)] = &[
    ("house", "n 1: a dwelling that serves as living quarters for one or more families; \"he has a house on Cape Cod\"\n2: the members of a business organization that owns or operates one or more establishments\nv 1: contain or cover; \"This box houses the gears\""),
    ("home", "n 1: where you live at a particular time; \"deliver the package to my home\""),
    ("book", "n 1: a written work or composition that has been published (printed on pages bound together)"),
    ("read", "v 1: interpret something that is written or printed; \"read the advertisement\""),
];

/// Installs a fake "wordnet" record with a tiny dictionary (for screenshots and tests).
pub fn seed_installed(paths: &Paths, id: &str, name: &str) -> io::Result<()> {
    let dir = paths.dir(id);
    write_stardict(&dir, id, name, SAMPLE)?;
    fs::write(dir.join("copyright"), "WordNet Release 3.0\n\nThis software and database is being provided to you, the LICENSEE, by Princeton University under the following license. By obtaining, using and/or copying this software and database, you agree that you have read, understood, and will comply with these terms and conditions.:\n\nPermission to use, copy, modify and distribute this software and database and its documentation for any purpose and without fee or royalty is hereby granted, provided that you agree to comply with the following copyright notice and statements, including the disclaimer, and that the same appear on ALL copies of the software, database and documentation, including modifications that you make for internal use or for distribution.\n\nWordNet 3.0 Copyright 2006 by Princeton University. All rights reserved.\n")?;
    let rec = Record {
        id: id.into(),
        name: name.into(),
        from: "eng".into(),
        to: "eng".into(),
        source: "Debian".into(),
        edition: "3.0-39".into(),
        licence: "WordNet-3.0".into(),
        licence_url: "https://wordnet.princeton.edu/license-and-commercial-use".into(),
        attribution: "WordNet 3.0 Copyright 2006 by Princeton University. All rights reserved."
            .into(),
        homepage: "https://wordnet.princeton.edu/".into(),
        url: "https://deb.debian.org/debian/pool/main/w/wordnet/dict-wn_3.0-39_all.deb".into(),
        sha256: "bb4f2b19b6130443c432ccb3eb44d4888d440aae6f8b5ac5d196c13ae66207b2".into(),
        words: 147_000,
        bytes: 21_400_000,
        ifo: format!("{id}.ifo"),
        sample: "house".into(),
        docs: vec!["copyright".into()],
    };
    fs::write(dir.join(install::ABOUT), install::about_text(&rec))?;
    fs::write(
        dir.join(install::RECORD),
        serde_json::to_vec_pretty(&rec).unwrap(),
    )
}

pub fn app(env: &AppEnv, scene: &str) -> DictApp {
    let paths = Paths::new(&crate::app::books_root(env), &env.data);
    let free_bytes: u64 = if scene == "nospace" {
        18_000_000
    } else {
        5_200_000_000
    };
    let free: FreeFn = Arc::new(move |_: &Path| Ok(free_bytes));
    if matches!(
        scene,
        "installed" | "lookup" | "licence" | "remove" | "detail-installed" | "language"
    ) {
        let _ = seed_installed(&paths, "wordnet", "WordNet 3.0");
    }
    let mut a = DictApp::with(paths, Arc::new(NoNet), free, false);
    let first_bilingual = a
        .catalogue()
        .dictionaries
        .iter()
        .find(|d| !d.monolingual() && d.from == "eng")
        .map(|d| d.id.clone())
        .unwrap_or_default();
    match scene {
        "language" => a.apply(Msg::OpenLanguage("eng".into())),
        "detail" => {
            a.apply(Msg::OpenLanguage("eng".into()));
            a.apply(Msg::OpenDict(first_bilingual));
        }
        "detail-installed" => a.apply(Msg::OpenDict("wordnet".into())),
        "installed" => a.apply(Msg::OpenInstalled),
        "progress" => {
            a.apply(Msg::OpenDict("gcide".into()));
            a.demo_progress("gcide", 6_300_000);
        }
        "lookup" => {
            a.apply(Msg::OpenDict("wordnet".into()));
            a.apply(Msg::TryWord("wordnet".into()));
            a.settle();
        }
        "licence" => {
            a.apply(Msg::OpenDict("wordnet".into()));
            a.apply(Msg::Licence("wordnet".into()));
        }
        "remove" => {
            a.apply(Msg::OpenDict("wordnet".into()));
            a.apply(Msg::AskRemove("wordnet".into()));
        }
        "nospace" => {
            a.apply(Msg::OpenLanguage("deu".into()));
            a.apply(Msg::OpenDict("freedict-deu-eng".into()));
        }
        "offline" => {
            a.apply(Msg::OpenDict("wordnet".into()));
            a.apply(Msg::Download("wordnet".into()));
            a.settle();
        }
        _ => {}
    }
    a
}
