//! Taps through the Fonts UI in the sim with an in-memory transport: filter, open, download,
//! Wi-Fi gating, remove, low storage.

use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::rosie_platform::WifiState;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_fonts::app::Fonts;
use rosie_fonts::catalog::{parse, Catalogue};
use rosie_fonts::install::Installer;
use rosie_fonts::net::{NetError, Response, Transport};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Mem {
    files: HashMap<String, Vec<u8>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Transport for Mem {
    fn get(&self, url: &str, _from: u64) -> Result<Response, NetError> {
        self.log.lock().unwrap().push(url.to_string());
        let d = self.files.get(url).cloned().ok_or(NetError::Http(404))?;
        Ok(Response {
            status: 200,
            len: Some(d.len() as u64),
            range_start: None,
            body: Box::new(Cursor::new(d)),
        })
    }
}

fn hex(d: &[u8]) -> String {
    Sha256::digest(d)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn bitter() -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../rosie/assets/fonts/Bitter-Regular.ttf");
    std::fs::read(p).ok()
}

struct Rig {
    dir: tempfile::TempDir,
    log: Arc<Mutex<Vec<String>>>,
    font: Vec<u8>,
}

fn env(dir: &Path) -> AppEnv {
    AppEnv::from_lookup(|k| match k {
        "ROSIE_BOOKS" => Some(dir.join("books").display().to_string()),
        "ROSIE_APP_DATA" => Some(dir.join("data").display().to_string()),
        _ => None,
    })
}

fn catalogue(font: &[u8]) -> Catalogue {
    let fam = |id: &str, name: &str, cat: &str| {
        serde_json::json!({"id":id,"name":name,"category":cat,"scripts":["latin"],"designer":"D","description":"d","licence":"OFL-1.1",
        "licence_file":{"file":format!("{name}-LICENSE.txt"),"url":format!("https://h/{id}/l"),"sha256":hex(b"licence"),"size":7},
        "files":[{"face":"regular","file":format!("{name}-Regular.ttf"),"url":format!("https://h/{id}/r"),"sha256":hex(font),"size":font.len()}]})
    };
    let doc = serde_json::json!({"format":1,"version":1,"generated":"","families":[fam("zed","Zed","serif"),fam("mono1","Monty","mono")]});
    parse(doc.to_string().as_bytes()).unwrap()
}

impl Rig {
    fn new() -> Option<Rig> {
        Some(Rig {
            dir: tempfile::tempdir().unwrap(),
            log: Arc::default(),
            font: bitter()?,
        })
    }

    fn fonts_dir(&self) -> PathBuf {
        self.dir.path().join("books/fonts")
    }

    fn files(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.fonts_dir())
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| !n.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    fn app(&self, free: Option<u64>) -> Fonts {
        let mut files = HashMap::new();
        for id in ["zed", "mono1"] {
            files.insert(format!("https://h/{id}/r"), self.font.clone());
            files.insert(format!("https://h/{id}/l"), b"licence".to_vec());
        }
        let e = env(self.dir.path());
        let mut inst = Installer::new(&e.books, &e.data);
        if let Some(f) = free {
            inst.free_space = Box::new(move |_| Ok(f));
        }
        let mut a = Fonts::with_catalogue(
            &e,
            catalogue(&self.font),
            inst,
            Arc::new(Mem {
                files,
                log: self.log.clone(),
            }),
            String::new(),
        );
        a.join_jobs_in_tick();
        a
    }

    fn run(&self, app: Fonts, script: &str, setup: impl FnOnce(&SimHandle)) {
        let (p, h) = headless_in(self.dir.path());
        setup(&h);
        h.borrow_mut().script = parse_script(script).unwrap();
        run_with(app, p, env(self.dir.path())).unwrap();
    }
}

const ROW1: &str = "tap 400 230";
const BOTTOM: &str = "tap 400 1136";
const WAITS: &str = "wait 500\nwait 500\nwait 500";

#[test]
fn download_installs_then_remove_deletes() {
    let Some(r) = Rig::new() else { return };
    r.run(r.app(None), &format!("{ROW1}\n{BOTTOM}\n{WAITS}"), |_| {});
    assert_eq!(r.files(), ["Zed-LICENSE.txt", "Zed-Regular.ttf"]);
    // Second run: the family is installed, so the button is Remove; confirm deletes the files.
    r.run(
        r.app(None),
        &format!("{ROW1}\n{BOTTOM}\ntap 400 1050\n{WAITS}"),
        |_| {},
    );
    assert!(r.files().is_empty(), "left: {:?}", r.files());
}

#[test]
fn cancel_on_the_confirm_screen_keeps_the_files() {
    let Some(r) = Rig::new() else { return };
    r.run(r.app(None), &format!("{ROW1}\n{BOTTOM}\n{WAITS}"), |_| {});
    r.run(
        r.app(None),
        &format!("{ROW1}\n{BOTTOM}\n{BOTTOM}\n{WAITS}"),
        |_| {},
    );
    assert_eq!(r.files().len(), 2);
}

#[test]
fn filter_selects_the_family_that_opens() {
    let Some(r) = Rig::new() else { return };
    // Mono is the 5th segment; its only family is Monty.
    r.run(
        r.app(None),
        &format!("tap 518 148\n{ROW1}\n{BOTTOM}\n{WAITS}"),
        |_| {},
    );
    assert_eq!(r.files(), ["Monty-LICENSE.txt", "Monty-Regular.ttf"]);
}

#[test]
fn wifi_off_starts_no_download() {
    let Some(r) = Rig::new() else { return };
    r.run(r.app(None), &format!("{ROW1}\n{BOTTOM}\n{WAITS}"), |h| {
        let w = &mut h.borrow_mut().wifi;
        w.enabled = false;
        w.state = WifiState::Off;
    });
    assert!(r.files().is_empty());
    assert!(
        r.log.lock().unwrap().is_empty(),
        "network touched while Wi-Fi was off"
    );
}

#[test]
fn turn_on_wifi_continues_the_download() {
    let Some(r) = Rig::new() else { return };
    r.run(
        r.app(None),
        &format!("{ROW1}\n{BOTTOM}\ntap 400 1047\n{WAITS}\n{WAITS}"),
        |h| {
            let w = &mut h.borrow_mut().wifi;
            w.enabled = false;
            w.state = WifiState::Off;
        },
    );
    assert_eq!(r.files(), ["Zed-LICENSE.txt", "Zed-Regular.ttf"]);
}

#[test]
fn low_storage_installs_nothing() {
    let Some(r) = Rig::new() else { return };
    r.run(
        r.app(Some(1000)),
        &format!("{ROW1}\n{BOTTOM}\n{WAITS}"),
        |_| {},
    );
    assert!(r.files().is_empty());
    assert!(
        r.log.lock().unwrap().is_empty(),
        "downloaded despite low storage"
    );
}
