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
        let file = if url.contains("/cards/search") {
            if !(url.contains("bolt") || url.contains("delver") || url.contains("light")) {
                return Err(NetError::Http { status: 404, details: None });
            }
            "search.json"
        } else if url.contains("/rulings") {
            "rulings.json"
        } else {
            "card.jpg"
        };
        std::fs::read(fixture_dir().join(file)).map_err(|e| NetError::Other(e.to_string()))
    }
}

pub fn fixture_cards() -> Vec<Card> {
    let body = std::fs::read(fixture_dir().join("search.json")).unwrap_or_default();
    scryfall::parse_search(&body, "").map(|f| f.cards).unwrap_or_default()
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
    let mut app = MtgApp::new(env, Worker::new(Arc::new(FixtureTransport { offline })));
    app.sim = true;
    app.seed_dice(7);
    let cards = fixture_cards();
    let find = |n: &str| cards.iter().find(|c| c.name().starts_with(n)).cloned().unwrap_or_default();
    match name {
        "life" => app.game = mid_game(4),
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
        "d6" | "2d6" | "d20" | "coin" | "first" => {
            app.tab = Tab::Dice;
            app.history = vec![Roll::D20(17), Roll::Coin(false), Roll::D6(2)];
            app.rolls = 4;
            app.roll = Some(match name {
                "d6" => Roll::D6(5),
                "2d6" => Roll::TwoD6(4, 6),
                "d20" => Roll::D20(20),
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
        "results" | "offline" | "nomatch" => {
            app.tab = Tab::Cards;
            app.query = if name == "nomatch" { "zzzzyx".into() } else { "lightning".into() };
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
            let seg = ["card", "image", "rulings", "info"].iter().position(|s| *s == name).unwrap_or(0);
            if let Some(o) = app.open.as_mut() {
                o.seg = seg;
            }
            app.load_part();
        }
        _ => {}
    }
    app
}

