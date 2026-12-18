//! The app: state, messages and what each one does. Screens are in `views`; the game
//! itself runs in `crate::play`.

pub mod demo;
mod kit;
mod views;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::canvas::GreyImage;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::El;
use rosie_app::{AppEnv, Ctx, Flow, RosieApp};

use crate::core::{H, W};
use crate::play::{self, Leave, Session};
use crate::shelf::{self, read_shot, Game, Meta, Saves, Settings, SLOTS, SPEEDS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Library,
    /// A game is open and waiting.
    Paused,
    /// The save slots: to save into (`true`) or to load from.
    Slots(bool),
    /// "Start over?"
    Restart,
    Settings,
    Help,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The X of the header: back one step, out of the app from the library.
    Close,
    /// Home key: keep everything and leave.
    Quit,
    Back,
    /// Start or go on with the game of this key.
    Open(String),
    /// Look for games again.
    Rescan,
    Page(usize),
    Resume,
    Slots(bool),
    Slot(usize),
    ToggleFast,
    AskRestart,
    Restart,
    /// Back to the list of games.
    Leave,
    Settings,
    Help,
    Speed(usize),
    PageKeys,
    Art,
}

pub struct InkApp {
    data: PathBuf,
    books: PathBuf,
    pub settings: Settings,
    pub games: Vec<Game>,
    pub screen: Screen,
    /// Where Settings and Help go back to.
    behind: Screen,
    pub session: Option<Session>,
    pub page: usize,
    /// Something to tell: why a game did not start, or that a slot was saved.
    pub notice: Option<String>,
    utc_offset: i32,
    shots: HashMap<String, Option<Rc<GreyImage>>>,
    metas: HashMap<String, Meta>,
}

pub fn picture(grey: Vec<u8>) -> Rc<GreyImage> {
    Rc::new(GreyImage {
        width: W as u32,
        height: H as u32,
        pixels: grey,
    })
}

impl InkApp {
    pub fn from_env(env: &AppEnv) -> InkApp {
        let mut app = InkApp {
            data: env.data.clone(),
            books: env.books.clone(),
            settings: Settings::load(&env.data),
            games: Vec::new(),
            screen: Screen::Library,
            behind: Screen::Library,
            session: None,
            page: 0,
            notice: None,
            utc_offset: 0,
            shots: HashMap::new(),
            metas: HashMap::new(),
        };
        app.rescan();
        app
    }

    /// The games on the reader, and last the practice room.
    pub fn rescan(&mut self) {
        self.games = shelf::scan(&self.books);
        self.games.push(Game::practice());
        self.shots.clear();
        self.metas.clear();
        self.page = 0;
    }

    /// Games the player put on the reader (all but the practice room).
    fn own_games(&self) -> usize {
        self.games.iter().filter(|g| g.path.is_some()).count()
    }

    fn game(&self, key: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.key == key)
    }

    /// The picture the game was left at.
    fn shot(&mut self, key: &str) -> Option<Rc<GreyImage>> {
        let data = &self.data;
        self.shots
            .entry(key.to_string())
            .or_insert_with(|| read_shot(&Saves::new(data, key).auto_shot()).map(picture))
            .clone()
    }

    fn meta(&mut self, key: &str) -> Meta {
        let data = &self.data;
        self.metas
            .entry(key.to_string())
            .or_insert_with(|| Saves::new(data, key).meta())
            .clone()
    }

    /// The game to offer at the top: the last one played, if it is still there.
    fn last(&self) -> Option<Game> {
        let key = self.settings.last.as_deref()?;
        let game = self.game(key)?;
        Saves::new(&self.data, key)
            .auto()
            .exists()
            .then(|| game.clone())
    }

    fn now(cx: &mut Ctx) -> i64 {
        cx.platform_mut().clock.unix()
    }

    /// Hand the screen to the game until the player comes back.
    fn play(&mut self, cx: &mut Ctx) -> Flow {
        let Some(s) = self.session.as_mut() else {
            return Flow::Stay;
        };
        self.notice = None;
        let leave = play::run(s, cx, &self.settings);
        self.shots.remove(&s.game.key);
        self.metas.remove(&s.game.key);
        match leave {
            Leave::ScriptEnd => Flow::Stay,
            Leave::Exit => Flow::Exit(0),
            Leave::Menu => {
                self.utc_offset = cx.platform_mut().clock.utc_offset();
                self.screen = Screen::Paused;
                cx.request_full_refresh();
                Flow::Redraw(Change::Screen)
            }
        }
    }

    fn open(&mut self, key: &str, cx: &mut Ctx) -> Flow {
        let Some(game) = self.game(key).cloned() else {
            return Flow::Stay;
        };
        match Session::open(&game, &self.data, Self::now(cx)) {
            Ok(s) => {
                self.session = Some(s);
                self.settings.last = Some(game.key);
                self.settings.save(&self.data);
                self.play(cx)
            }
            Err(why) => {
                self.notice = Some(format!("{}: {why}", game.name));
                Flow::Redraw(Change::Content)
            }
        }
    }

    fn back(&mut self) -> Flow {
        self.notice = None;
        match self.screen {
            Screen::Library => return Flow::Exit(0),
            // The game was kept when it stopped; nothing more to write.
            Screen::Paused => {
                self.session = None;
                self.screen = Screen::Library;
            }
            Screen::Slots(_) | Screen::Restart => self.screen = Screen::Paused,
            Screen::Settings | Screen::Help => self.screen = self.behind,
        }
        Flow::Redraw(Change::Screen)
    }

    fn go(&mut self, to: Screen) -> Flow {
        if !matches!(self.screen, Screen::Settings | Screen::Help) {
            self.behind = self.screen;
        }
        self.notice = None;
        self.screen = to;
        Flow::Redraw(Change::Screen)
    }
}

impl RosieApp for InkApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        // A button let go of goes down onto its shadow first; the panel shows that before
        // what the button does.
        let sunk = kit::take_touched().map(|r| {
            let (mut up, mut down) = (Vec::new(), Vec::new());
            let _ = cx.draw_raw_as(Change::Pressed, |c| {
                up = kit::region(c, r);
                kit::sink(c, r);
                down = kit::region(c, r);
            });
            (r, up, down)
        });
        let flow = self.handle(msg, cx);
        if let (Flow::Stay, Some((r, up, down))) = (&flow, sunk) {
            // Nothing else was drawn: the button comes up again (unless something else
            // was drawn there meanwhile, such as the game's picture).
            let _ = cx.draw_raw_as(Change::Pressed, |c| {
                if kit::region(c, r) == down {
                    kit::paste(c, r, &up);
                }
            });
        }
        flow
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        let pages = views::pages(self.games.len(), self.last().is_some());
        match key {
            Key::Home => Some(Msg::Quit),
            Key::Back => Some(Msg::Back),
            // In the menu of a game, the keys that play also go back to playing.
            Key::Enter | Key::Menu if self.screen == Screen::Paused => Some(Msg::Resume),
            Key::PageForward if self.screen == Screen::Library && self.page + 1 < pages => {
                Some(Msg::Page(self.page + 1))
            }
            Key::PageBack if self.screen == Screen::Library && self.page > 0 => {
                Some(Msg::Page(self.page - 1))
            }
            _ => None,
        }
    }
}

impl InkApp {
    /// What a message does.
    fn handle(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Quit => Flow::Exit(0),
            Msg::Close | Msg::Back => self.back(),
            Msg::Leave => {
                self.session = None;
                self.notice = None;
                self.screen = Screen::Library;
                Flow::Redraw(Change::Screen)
            }
            Msg::Open(key) => self.open(&key, cx),
            Msg::Rescan => {
                self.rescan();
                self.notice = Some(match self.own_games() {
                    0 => "No game files were found.".into(),
                    1 => "One game found.".into(),
                    n => format!("{n} games found."),
                });
                Flow::Redraw(Change::Content)
            }
            Msg::Page(p) => {
                self.page = p;
                Flow::Redraw(Change::Content)
            }
            Msg::Resume => self.play(cx),
            Msg::Slots(save) => {
                self.utc_offset = cx.platform_mut().clock.utc_offset();
                self.go(Screen::Slots(save))
            }
            Msg::Slot(n) if n < SLOTS => {
                let now = Self::now(cx);
                let Some(s) = self.session.as_mut() else {
                    return Flow::Stay;
                };
                if self.screen == Screen::Slots(true) {
                    s.save_slot(n, now);
                    self.notice = Some(format!("Saved in file {}.", n + 1));
                    self.screen = Screen::Paused;
                    Flow::Redraw(Change::Screen)
                } else {
                    match s.load_slot(n) {
                        Ok(()) => self.play(cx),
                        Err(why) => {
                            self.notice = Some(why);
                            Flow::Redraw(Change::Content)
                        }
                    }
                }
            }
            Msg::Slot(_) => Flow::Stay,
            Msg::ToggleFast => {
                if let Some(s) = self.session.as_mut() {
                    s.fast = !s.fast;
                }
                Flow::Redraw(Change::Content)
            }
            Msg::AskRestart => self.go(Screen::Restart),
            Msg::Restart => {
                let now = Self::now(cx);
                let Some(s) = self.session.as_mut() else {
                    return Flow::Stay;
                };
                match s.restart(now) {
                    Ok(()) => self.play(cx),
                    Err(why) => {
                        self.notice = Some(why);
                        self.screen = Screen::Paused;
                        Flow::Redraw(Change::Screen)
                    }
                }
            }
            Msg::Settings => self.go(Screen::Settings),
            Msg::Help => self.go(Screen::Help),
            Msg::Speed(i) => {
                self.settings.speed = SPEEDS[i.min(SPEEDS.len() - 1)];
                self.settings.save(&self.data);
                Flow::Redraw(Change::Content)
            }
            Msg::PageKeys => {
                self.settings.page_keys = !self.settings.page_keys;
                self.settings.save(&self.data);
                Flow::Redraw(Change::Content)
            }
            Msg::Art => {
                self.settings.art = !self.settings.art;
                self.settings.save(&self.data);
                Flow::Redraw(Change::Content)
            }
        }
    }
}
