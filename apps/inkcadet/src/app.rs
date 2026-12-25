//! The app: the game has the screen to itself ([`run`]) but for one moment, when a new high
//! score is given a name. Then the SDK has it, and the keyboard is Rosie's own.

use std::rc::Rc;
use std::time::{Duration, Instant};

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::{self, keyboard, El, ElExt, KeyPress, KeyboardState, Widget};
use rosie_app::rosie_ui::Rect;
use rosie_app::{Ctx, Flow, RosieApp, TypedKey};

use crate::gui::{Over, ABOVE_KEYBOARD};
use crate::run::{self, End, Game};

/// The most a name may take in the engine's table.
const NAME_BYTES: usize = 31;
/// And the most that fits the dialog.
const NAME_CHARS: usize = 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    Run,
    Key(KeyPress),
    Named,
}

/// How long the keyboard waits after a game: the fingers are still on the flippers, which are
/// where its keys come up.
const HANDS_OFF: Duration = Duration::from_millis(1200);

struct Naming {
    since: Option<Instant>,
    place: usize,
    name: String,
    keys: KeyboardState,
}

#[derive(Default)]
pub struct App {
    game: Option<Game>,
    naming: Option<Naming>,
    /// The game's window as it is drawn, for the SDK to show.
    window: Rc<Vec<u8>>,
    /// The panel has that window.
    shown: bool,
    ended: bool,
}

/// The game's window, or the top of it.
struct Window {
    pixels: Rc<Vec<u8>>,
    height: u32,
    ok: Option<Rect>,
    rect: Rect,
}

impl Widget<Msg> for Window {
    fn measure(&mut self, _: &mut widget::Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, self.height)
    }
    fn layout(&mut self, _: &mut widget::Ctx, r: Rect) {
        self.rect = r;
    }
    fn draw(&self, _: &mut widget::Ctx, c: &mut Canvas) {
        let n = self.pixels.len().min((c.width * self.height) as usize);
        c.pixels[..n].copy_from_slice(&self.pixels[..n]);
    }
    fn rect(&self) -> Rect {
        self.rect
    }
    fn tap(&self, x: i32, y: i32) -> Option<(Msg, Rect)> {
        let r = self.ok.filter(|r| r.contains(x, y))?;
        Some((Msg::Named, r))
    }
}

impl App {
    /// Draw the window with the high scores on it: the name being typed, or the table.
    fn draw(&mut self, cx: &mut Ctx, place: usize) {
        let Some(g) = &mut self.game else { return };
        g.over = Some(Over::Scores {
            new: Some(place),
            edit: self.naming.as_ref().map(|n| n.name.clone()),
        });
        g.compose(cx);
        self.window = Rc::new(g.canvas.pixels.clone());
    }

    fn named(&mut self, cx: &mut Ctx) -> Flow {
        let Some(n) = self.naming.take() else {
            return Flow::Stay;
        };
        if let Some(g) = &mut self.game {
            g.name_score(n.place, &n.name);
        }
        self.draw(cx, n.place);
        self.shown = true;
        // Shown by the SDK, which so takes the keyboard's rows back; then the game goes on.
        Flow::Redraw(Change::Screen)
    }

    fn play(&mut self, cx: &mut Ctx) -> Flow {
        let mut g = self.game.take().unwrap_or_else(|| Game::new(cx));
        let end = run::run(&mut g, cx, std::mem::take(&mut self.shown));
        let known = g.settings.name.clone();
        self.game = Some(g);
        match end {
            End::Exit => Flow::Exit(0),
            End::ScriptEnd => {
                self.ended = true;
                Flow::Stay
            }
            End::Name(place) => {
                let name = if known.is_empty() {
                    self.game
                        .as_ref()
                        .map_or(String::new(), |g| g.score_name(place))
                } else {
                    known
                };
                // (The sim's clock is its script's.)
                let sim = cx.platform_mut().name == "sim";
                self.naming = Some(Naming {
                    since: (!sim).then(Instant::now),
                    place,
                    name,
                    keys: KeyboardState::default(),
                });
                self.draw(cx, place);
                // The SDK does not know what the game drew: the whole panel anew.
                cx.request_full_refresh();
                Flow::Redraw(Change::Screen)
            }
        }
    }
}

impl RosieApp for App {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let (_, h) = cx.size();
        let typing = self.naming.as_ref().filter(|_| !cx.has_keyboard());
        let window = Window {
            pixels: self.window.clone(),
            height: if typing.is_some() {
                ABOVE_KEYBOARD as u32
            } else {
                h
            },
            ok: self
                .naming
                .as_ref()
                .and(self.game.as_ref())
                .and_then(|g| g.ok()),
            rect: Rect::default(),
        }
        .el();
        match typing {
            Some(n) => widget::column(vec![
                window,
                keyboard(n.keys, Msg::Key).enter_label("OK").el(),
            ])
            .el(),
            None => window,
        }
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Run => self.play(cx),
            Msg::Named => self.named(cx),
            Msg::Key(k) => {
                let Some(n) = &mut self.naming else {
                    return Flow::Stay;
                };
                if n.since.is_some_and(|t| t.elapsed() < HANDS_OFF) {
                    return Flow::Stay;
                }
                let was = n.name.clone();
                match n.keys.apply(k, &mut n.name) {
                    Some(KeyPress::Enter | KeyPress::Hide) => return self.named(cx),
                    _ if n.name.len() > NAME_BYTES || n.name.chars().count() > NAME_CHARS => {
                        n.name = was
                    }
                    _ => {}
                }
                let place = n.place;
                self.draw(cx, place);
                Flow::Redraw(Change::Typing)
            }
        }
    }

    fn typed(&mut self, key: TypedKey, _cx: &mut Ctx) -> Option<Msg> {
        self.naming.as_ref()?;
        key.key_press().map(Msg::Key)
    }

    fn devices_changed(&mut self, _: u8, _: u8, _: &mut Ctx) -> Option<Msg> {
        // The on-screen keyboard comes and goes with a USB one: drawn again as it is.
        self.naming.as_ref().map(|_| Msg::Key(KeyPress::Letters))
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        (self.naming.is_none() && !self.ended).then_some(Msg::Run)
    }

    fn tick_every(&self) -> Option<Duration> {
        let idle = self.naming.is_some() || self.ended;
        Some(Duration::from_millis(if idle { 3_600_000 } else { 1 }))
    }
}
