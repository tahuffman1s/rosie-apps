//! Demo scenes on fixture data, without networking: screenshots in the sim and UI tests.
//! Scenes: empty, home, add, add-kb, add-error, add-login, browse, books, books-2, book,
//! book-saved, downloading, locked, search, results, noresults, downloads, source, remove,
//! delete, offline, login, notcatalog.

use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use rosie_app::AppEnv;

use super::{AddPhase, Dl, How, Load, OpdsApp, Screen, Shelf, Tab, F_URL};
use crate::net::{Head, NetError, Request, Response, Transport};
use crate::opds::{self, Feed, Search};
use crate::store::Saved;
use crate::worker::{Done, Job, Login, Progress, Worker};

pub const ROOT: &str = "https://books.example/opds";
/// The login the fixture's "Members only" shelf takes.
pub const MEMBER: (&str, &str) = ("reader", "anchor");
/// What a fixture download is made of.
pub const BOOK_BYTES: &[u8] = b"PK\x03\x04 a made-up book for the tests ";

pub fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Answers from `tests/fixtures` for the library at [`ROOT`]. `offline` fails every request.
#[derive(Default)]
pub struct FixtureTransport {
    pub offline: bool,
}

impl FixtureTransport {
    fn file(&self, req: &Request) -> Result<(&'static str, &'static str), NetError> {
        if self.offline {
            return Err(NetError::Offline);
        }
        let Some(path) = req.url.strip_prefix("https://books.example") else {
            // Any other host is a web site without a catalog.
            return if req.url.starts_with("http://") {
                Err(NetError::Offline)
            } else {
                Ok(("page.html", "text/html"))
            };
        };
        let atom = "application/atom+xml;profile=opds-catalog";
        let member = req
            .auth
            .as_ref()
            .is_some_and(|a| (a.user.as_str(), a.pass.as_str()) == MEMBER);
        Ok(match path {
            "/opds" | "/opds/" => ("root.xml", atom),
            "/opds/new" | "/opds/popular" => ("new.xml", atom),
            "/opds/new?page=2" => ("new2.xml", atom),
            "/opds/search.xml" => ("osd.xml", "application/opensearchdescription+xml"),
            "/opds/private" if member => ("new2.xml", atom),
            "/opds/private" => return Err(NetError::Login),
            "/" | "" => ("page.html", "text/html"),
            p if p.starts_with("/opds/search?q=") => {
                if p.to_ascii_lowercase().contains("whale") {
                    ("search.xml", atom)
                } else {
                    ("empty.xml", atom)
                }
            }
            p if p.starts_with("/opds/author/") => ("search.xml", atom),
            p if p.starts_with("/covers/") => ("cover.png", "image/png"),
            _ => return Err(NetError::Http(404)),
        })
    }
}

impl Transport for FixtureTransport {
    fn get(&self, req: &Request, _max: usize) -> Result<Response, NetError> {
        let (file, content_type) = self.file(req)?;
        let body =
            std::fs::read(fixture_dir().join(file)).map_err(|e| NetError::Other(e.to_string()))?;
        Ok(Response {
            url: req.url.clone(),
            content_type: content_type.into(),
            body,
        })
    }

    fn download(
        &self,
        req: &Request,
        to: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<Head, NetError> {
        if self.offline {
            return Err(NetError::Offline);
        }
        if !req.url.starts_with("https://books.example/get/") {
            return Err(NetError::Http(404));
        }
        // The address is part of the file, so two books differ.
        let body = [BOOK_BYTES, req.url.as_bytes()].concat();
        crate::net::copy(&body[..], to, Some(body.len() as u64), progress)?;
        Ok(Head {
            content_type: "application/epub+zip".into(),
            length: Some(body.len() as u64),
        })
    }
}

/// The real network through the `curl` program. For development machines whose network needs
/// a proxy or its own certificates, which the app's own client (rustls with built-in roots,
/// as on the device) does not use: `OPDS_DEMO=live:<address>`.
pub struct CurlTransport;

impl CurlTransport {
    fn run(req: &Request, extra: &[&str]) -> Result<(u16, String, Vec<u8>), NetError> {
        let ua = concat!(
            "rosie-opds/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/tahuffman1s/rosie-apps)"
        );
        let mut cmd = std::process::Command::new("curl");
        cmd.args([
            "-sS",
            "-L",
            "--max-redirs",
            "5",
            "--compressed",
            "-A",
            ua,
            "-w",
            "\n%{http_code} %{content_type}",
        ])
        .args(extra);
        if let Some(a) = &req.auth {
            cmd.args(["-H", &format!("Authorization: {}", a.header())]);
        }
        let out = cmd
            .args(["--", &req.url])
            .output()
            .map_err(|e| NetError::Other(e.to_string()))?;
        if !out.status.success() {
            return Err(NetError::Offline);
        }
        let at = out
            .stdout
            .iter()
            .rposition(|b| *b == b'\n')
            .ok_or(NetError::Other("curl".into()))?;
        let tail = String::from_utf8_lossy(&out.stdout[at + 1..]).to_string();
        let (status, ctype) = tail.split_once(' ').unwrap_or((&tail, ""));
        let status: u16 = status
            .trim()
            .parse()
            .map_err(|_| NetError::Other("curl".into()))?;
        match status {
            200..=299 => Ok((status, ctype.trim().to_string(), out.stdout[..at].to_vec())),
            401 => Err(NetError::Login),
            s => Err(NetError::Http(s)),
        }
    }
}

impl Transport for CurlTransport {
    fn get(&self, req: &Request, max: usize) -> Result<Response, NetError> {
        let (_, content_type, body) = Self::run(req, &["--max-time", "60"])?;
        if body.len() > max {
            return Err(NetError::TooLarge);
        }
        Ok(Response {
            url: req.url.clone(),
            content_type,
            body,
        })
    }

    fn download(
        &self,
        req: &Request,
        to: &mut dyn Write,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> Result<Head, NetError> {
        let (_, content_type, body) = Self::run(req, &[])?;
        crate::net::copy(&body[..], to, Some(body.len() as u64), progress)?;
        Ok(Head {
            content_type: content_type.to_ascii_lowercase(),
            length: Some(body.len() as u64),
        })
    }
}

/// A fixture document as a feed.
pub fn fixture_feed(file: &str, url: &str) -> Feed {
    let body = std::fs::read_to_string(fixture_dir().join(file)).unwrap_or_default();
    opds::parse(&body, url).unwrap_or_default()
}

impl OpdsApp {
    /// Wait for everything asked of the worker and take it in.
    pub fn settle(&mut self) {
        while self.worker.busy() {
            for d in self.worker.poll(Some(std::time::Duration::from_secs(30))) {
                self.take(d);
            }
        }
    }

    /// The fixture library as a kept catalog; its id.
    pub fn add_fixture_catalog(&mut self) -> u32 {
        let id = self.sources.put("Harbour Library", ROOT, None).unwrap_or(1);
        self.sources.save(&self.data);
        id
    }

    fn demo_shelf(&mut self, title: &str, path: &str, file: &str) {
        let url = format!("https://books.example{path}");
        let feed = fixture_feed(file, &url);
        self.shelves.push(Shelf {
            title: title.into(),
            how: How::Url(url),
            feed: Load::Ready(Rc::new(feed)),
            more: Load::Idle,
            page: 0,
            login_failed: false,
        });
        self.screen = Screen::Browse;
    }

    /// Pretend the file of the open book was downloaded before.
    fn demo_saved(&mut self, entry: usize, file: usize) {
        let feed = fixture_feed("new.xml", "https://books.example/opds/new");
        let Some(e) = feed.entries.get(entry) else {
            return;
        };
        let Some(f) = e.files.get(file) else { return };
        let dir = self.books_dir();
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!(
            "{}.{}",
            crate::store::book_stem(&e.title, &e.authors[0]),
            f.format.ext()
        ));
        let _ = std::fs::write(&path, BOOK_BYTES);
        self.downloads.add(Saved {
            title: e.title.clone(),
            author: e.author_line(),
            path,
            href: f.href.clone(),
            from: "Harbour Library".into(),
        });
        self.downloads.save(&self.data);
    }
}

/// The app set up for the scene `name` (see the top of this file for the list).
pub fn scene(env: &AppEnv, name: &str) -> OpdsApp {
    let live = name.strip_prefix("live:");
    let transport: Arc<dyn Transport> = if live.is_some() {
        Arc::new(CurlTransport)
    } else {
        Arc::new(FixtureTransport {
            offline: name == "offline",
        })
    };
    let mut app = OpdsApp::new(env, Worker::new(transport));
    app.sim = true;
    if let Some(address) = live {
        let _ = app.open_form(None);
        app.fields[F_URL] = address.to_string();
        let _ = app.submit();
        return app;
    }
    if name == "empty" {
        return app;
    }
    let id = app.add_fixture_catalog();
    let _ = app.sources.put(
        "Project Gutenberg",
        "https://m.gutenberg.org/ebooks.opds/",
        None,
    );
    let _ = app.sources.put(
        "Calibre at home",
        "http://192.168.1.20:8080/opds",
        Some(crate::net::Auth {
            user: "sam".into(),
            pass: "x".into(),
        }),
    );
    let browse = |app: &mut OpdsApp| {
        let s = app.sources.get(id).cloned().unwrap_or_default();
        app.enter(s.id, s.title.clone(), s.url.clone(), s.auth());
        app.demo_shelf("Harbour Library", "/opds", "root.xml");
    };
    match name {
        "add" | "add-kb" | "add-error" | "add-login" | "notcatalog" => {
            let _ = app.open_form(None);
            match name {
                "add-kb" => {
                    app.fields[F_URL] = "books.example/opds".into();
                    app.cursors[F_URL] = 18;
                    app.focus = Some(F_URL);
                }
                "add-error" => {
                    app.fields[F_URL] = "tech news".into();
                    let _ = app.submit();
                }
                "add-login" => {
                    app.fields = [
                        "http://192.168.1.20:8080/opds".into(),
                        "sam".into(),
                        "secret".into(),
                    ];
                    app.phase = AddPhase::Failed(NetError::Login.message());
                }
                "notcatalog" => {
                    app.fields[F_URL] = "example.org".into();
                    let _ = app.submit();
                }
                _ => {}
            }
        }
        "source" => app.screen = Screen::Source(id),
        "remove" => app.screen = Screen::RemoveSource(id),
        "browse" | "search" => {
            browse(&mut app);
            if name == "search" {
                app.query = "whale".into();
                app.q_cursor = 5;
                app.q_open = true;
            }
        }
        "offline" => {
            let _ = app.open_source(id);
        }
        "login" => {
            browse(&mut app);
            let _ = app.push("Members only".into(), How::Url(format!("{ROOT}/private")));
        }
        "results" | "noresults" => {
            browse(&mut app);
            app.query = if name == "results" {
                "whale".into()
            } else {
                "zeppelin".into()
            };
            let _ = app.run_search();
        }
        "books" | "books-2" | "book" | "book-saved" | "downloading" | "locked" => {
            browse(&mut app);
            app.demo_shelf("New arrivals", "/opds/new", "new.xml");
            if name == "books" {
                app.demo_saved(2, 0);
            }
            if name == "books-2" || name == "locked" {
                let _ = app.more();
                app.settle();
                app.page = 1;
            }
            if name == "book-saved" {
                app.demo_saved(0, 0);
            }
            let pick = match name {
                "book" | "book-saved" | "downloading" => Some(0),
                "locked" => Some(11),
                _ => None,
            };
            if let Some(e) = pick.and_then(|i| app.feed().and_then(|f| f.entries.get(i).cloned())) {
                let _ = app.open_book(e);
            }
            if name == "downloading" {
                let progress = Arc::new(Progress::default());
                progress.set(1_310_720, Some(3_565_158));
                if let Some(o) = app.open.as_mut() {
                    o.dl = Dl::Running {
                        file: 0,
                        tag: 0,
                        progress,
                        shown: 0,
                    };
                }
            }
        }
        "downloads" | "delete" => {
            app.demo_saved(0, 0);
            app.demo_saved(3, 1);
            app.demo_saved(2, 0);
            app.tab = Tab::Downloads;
            if name == "delete" {
                app.screen = Screen::RemoveBook(0);
            }
        }
        _ => {}
    }
    app
}

/// Run one job on the fixture transport and wait for it (tests).
pub fn run_job(offline: bool, job: Job) -> Done {
    let w = Worker::new(Arc::new(FixtureTransport { offline }));
    w.request(job);
    w.poll(Some(std::time::Duration::from_secs(20))).remove(0)
}

/// A login for the fixture library.
pub fn fixture_login(member: bool) -> Login {
    Login {
        catalog: ROOT.into(),
        auth: member.then(|| crate::net::Auth {
            user: MEMBER.0.into(),
            pass: MEMBER.1.into(),
        }),
    }
}

/// The search of the fixture library, as its root feed gives it.
pub fn fixture_search() -> Search {
    Search::Description(format!("{ROOT}/search.xml"))
}
