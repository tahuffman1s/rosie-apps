//! Demo scenes on fixture data, without networking: screenshots in the sim and UI tests.

use std::path::PathBuf;
use std::sync::Arc;

use rosie_app::AppEnv;

use super::{MtgApp, Screen, Tab};
use crate::dice::Roll;
use crate::game::Game;
use crate::net::{NetError, Transport, Worker};
use crate::scryfall::{self, Card};

pub fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Answers from `tests/fixtures`: `search.json` for a search with "bolt" or "delver" in it (404
/// otherwise), `rulings.json`, `card.jpg` for any picture. `offline` fails every request.
#[derive(Default)]
pub struct FixtureTransport {
    pub offline: bool,
}

impl Transport for FixtureTransport {
    fn get(&self, url: &str, _max: usize) -> Result<Vec<u8>, NetError> {
        if self.offline {
            return Err(NetError::Offline);
        }
        if url.contains("svgs.scryfall.io") {
            return Err(NetError::Http {
                status: 404,
                details: None,
            });
        }
        let file = if url.contains("/cards/search") {
            if !(url.contains("bolt") || url.contains("delver") || url.contains("light")) {
                return Err(NetError::Http {
                    status: 404,
                    details: None,
                });
            }
            "search.json"
        } else if url.contains("/rulings") {
            "rulings.json"
        } else if let Some(id) = url.strip_prefix("https://api.scryfall.com/cards/") {
            // One card by id: taken from the search fixture.
            let body = std::fs::read(fixture_dir().join("search.json")).unwrap_or_default();
            let list: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| NetError::Bad)?;
            let card = list["data"]
                .as_array()
                .and_then(|a| a.iter().find(|c| c["id"] == id));
            return card
                .map(|c| c.to_string().into_bytes())
                .ok_or(NetError::Http {
                    status: 404,
                    details: None,
                });
        } else {
            "card.jpg"
        };
        std::fs::read(fixture_dir().join(file)).map_err(|e| NetError::Other(e.to_string()))
    }
}

/// The real Scryfall through the `curl` program, with the app's headers. For development
/// machines whose network needs a proxy or its own certificates, which the app's own client
/// (rustls with built-in roots, as on the device) does not use: `MTG_DEMO=live:<query>` and
/// `examples/fetch.rs --curl`.
pub struct CurlTransport;

impl Transport for CurlTransport {
    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, NetError> {
        let ua = concat!(
            "rosie-mtg/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/tahuffman1s/rosie-apps)"
        );
        let out = std::process::Command::new("curl")
            .args([
                "-sS",
                "--max-time",
                "45",
                "-A",
                ua,
                "-H",
                "Accept: application/json;q=0.9,*/*;q=0.8",
                "-w",
                "\n%{http_code}",
                "--",
                url,
            ])
            .output()
            .map_err(|e| NetError::Other(e.to_string()))?;
        if !out.status.success() {
            return Err(NetError::Offline);
        }
        let at = out
            .stdout
            .iter()
            .rposition(|b| *b == b'\n')
            .ok_or(NetError::Bad)?;
        let status: u16 = String::from_utf8_lossy(&out.stdout[at + 1..])
            .trim()
            .parse()
            .map_err(|_| NetError::Bad)?;
        let body = &out.stdout[..at];
        if status != 200 {
            return Err(NetError::Http {
                status,
                details: scryfall::parse_error(body),
            });
        }
        if body.len() > max {
            return Err(NetError::TooLarge);
        }
        Ok(body.to_vec())
    }
}

pub fn fixture_cards() -> Vec<Card> {
    let body = std::fs::read(fixture_dir().join("search.json")).unwrap_or_default();
    scryfall::parse_search(&body, "")
        .map(|f| f.cards)
        .unwrap_or_default()
}

/// A commander game some turns in.
pub fn mid_game(players: usize) -> Game {
    let mut g = Game::new(players, 40);
    g.life(0, -6);
    g.commander(0, 1, 9);
    g.poison(1, 4);
    g.life(1, 3);
    g.casts(1, 2);
    if players > 2 {
        g.life(2, -48);
    }
    if players > 3 {
        g.commander(3, 0, 21);
        g.casts(3, 1);
    }
    g
}

/// The app set up for the scene `name` (see the README for the list).
pub fn scene(env: &AppEnv, name: &str) -> MtgApp {
    let offline = name == "offline";
    let live = name.strip_prefix("live:");
    let transport: Arc<dyn Transport> = if live.is_some() {
        Arc::new(CurlTransport)
    } else {
        Arc::new(FixtureTransport { offline })
    };
    let mut app = MtgApp::new(env, Worker::new(transport));
    app.sim = true;
    app.seed_dice(7);
    let cards = fixture_cards();
    let find = |n: &str| {
        cards
            .iter()
            .find(|c| c.name().starts_with(n))
            .cloned()
            .unwrap_or_default()
    };
    match name {
        "life" => {
            app.game = mid_game(4);
            let now = std::time::Instant::now();
            app.pending[0] = Some((-6, now));
            app.pending[1] = Some((3, now));
        }
        "portrait" => {
            app.game = mid_game(4);
            app.game.landscape = false;
        }
        "log" => {
            app.game = mid_game(4);
            app.screen = Screen::Log;
        }
        "collection" | "filter" | "import" | "collection-empty" => {
            app.tab = Tab::Collection;
            // The export lies in the books folder, as if sent with LocalSend.
            let dir = env.books.join("Downloads");
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::copy(
                fixture_dir().join("manabox.csv"),
                dir.join("ManaBox_Collection.csv"),
            );
            app.books = env.books.clone();
            app.exports = crate::collection::find_exports(&app.books);
            match name {
                "import" => app.screen = Screen::Import,
                "collection-empty" => {}
                _ => {
                    let _ = app.import(0);
                    app.import_note = None;
                    if name == "filter" {
                        app.filter = "light".into();
                        app.filter_cursor = 5;
                        app.filter_open = true;
                        app.refilter();
                    }
                }
            }
        }
        "glossary" => app.tab = Tab::Keywords,
        "glossary-search" => {
            app.tab = Tab::Keywords;
            app.word = "strike".into();
            app.word_cursor = 6;
            app.word_open = true;
        }
        "life3" => app.game = mid_game(3),
        "life2" => {
            app.game = Game::new(2, 20);
            app.game.life(0, -7);
            app.game.poison(1, 2);
        }
        "upright" => {
            app.game = mid_game(4);
            app.game.facing = false;
        }
        "player" => {
            app.game = mid_game(4);
            app.screen = Screen::Player(0);
        }
        "setup" => {
            app.game = mid_game(4);
            app.screen = Screen::Setup;
        }
        "d6" | "2d6" | "d20" | "coin" | "first" | "4d8" | "10d6" | "3d12" | "2d10" | "3d4" => {
            app.tab = Tab::Dice;
            let d = |sides: u8, v: &[u8]| Roll::Dice {
                sides,
                values: v.to_vec(),
            };
            app.history = vec![d(20, &[17]), Roll::Coin(false), d(6, &[2])];
            app.rolls = 4;
            app.roll = Some(match name {
                "d6" => d(6, &[5]),
                "2d6" => d(6, &[4, 6]),
                "d20" => d(20, &[20]),
                "4d8" => d(8, &[7, 2, 8, 5]),
                "10d6" => d(6, &[1, 6, 3, 3, 5, 2, 6, 4, 1, 5]),
                "3d12" => d(12, &[11, 4, 9]),
                "2d10" => d(10, &[10, 3]),
                "3d4" => d(4, &[4, 1, 3]),
                "coin" => Roll::Coin(true),
                _ => Roll::Player(2),
            });
        }
        "dice" => app.tab = Tab::Dice,
        "cards" => app.tab = Tab::Cards,
        "recent" => {
            app.tab = Tab::Cards;
            app.recent = cards.clone();
        }
        "typing" => {
            app.tab = Tab::Cards;
            app.query = "lightning".into();
            app.cursor = 9;
            app.kb_open = true;
        }
        _ if live.is_some() => {
            app.tab = Tab::Cards;
            app.query = live.unwrap_or_default().to_string();
            let _ = app.run_search();
        }
        "results" | "offline" | "nomatch" => {
            app.tab = Tab::Cards;
            app.query = if name == "nomatch" {
                "zzzzyx".into()
            } else {
                "lightning".into()
            };
            let _ = app.run_search();
        }
        "card" | "image" | "rulings" | "info" | "faces" | "walker" | "symbols" => {
            app.tab = Tab::Cards;
            let card = find(match name {
                "faces" => "Delver",
                "walker" => "Jace",
                "symbols" => "Lightning Greaves",
                _ => "Lightning Bolt",
            });
            let _ = app.open_card(card);
            let seg = ["card", "image", "rulings", "info"]
                .iter()
                .position(|s| *s == name)
                .unwrap_or(0);
            if let Some(o) = app.open.as_mut() {
                o.seg = seg;
            }
            app.load_part();
        }
        _ => {}
    }
    app
}
