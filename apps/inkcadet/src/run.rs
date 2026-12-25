//! The game while it has the screen: the table through Tusche, the window around it, and
//! what the fingers and keys do.
//!
//! The engine is run to the present at every look ([`LOOK_MS`]) in its own steps of a 120th
//! of a second, and drawn once per look. While a menu or a dialog is open, or the reader
//! sleeps, its time stands still.

use std::time::{Duration, Instant};

use rosie_app::rosie_platform::{Event, Key, Refresh, TouchPhase, Waveform};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::gesture::{Dir, Gesture, Recognizer};
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;
use tusche::present::{Foresee, Options, Presenter, Rest};
use tusche::{Leave, Mode, Pace, Surface};

use crate::data::{self, Settings, Table};
use crate::dots::{self, H, PTILE, W};
use crate::engine::{Engine, Input, Score, State, PLACES, STEP_MS};
use crate::gui::{self, Act, Hits, Menu, Over, Shown, Side, SH, SIDE, SKY, SW, TABLE};

/// How often the table is looked at while it is played (ms).
const LOOK_MS: u64 = 16;
/// How often the side panel is, and how soon it may be sent again.
const SIDE_MS: u64 = 250;
/// How long the lights go on after a game is over. Then the table stands still, and the
/// reader rests, until it is touched.
const SHOW_MS: u64 = 20_000;
/// The most time made up for in one look: a hiccup must not cost the ball.
const CATCH_UP_MS: u64 = 100;

/// How soon the plunger may be drawn again while it moves.
const KNOB_MS: u64 = 60;
/// A swipe down that starts above this opens Rosie's quick settings, as a tap on the
/// [`SKY`] does (Rosie's `docs/apps.md`).
const QUICK_EDGE: i32 = 120;
/// Away for this much longer than was waited for: Rosie had stopped the app.
const STOPPED_MS: u64 = 1000;

const PACE: Pace = Pace {
    gap_ms: 14,
    big_percent: 30,
    settle_ms: None,
    max_in_flight: 48,
    flight_ms: 150,
    backoff_ms: 80,
    backoff_most_ms: 640,
    max_rects: 5,
    leave: Leave::Together,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Exit,
    /// A score for this place of the table needs a name.
    Name(usize),
    /// The sim's script was used up.
    ScriptEnd,
}

/// The time the loop goes by: the machine's, or the sim script's.
enum Clock {
    Real(Instant),
    Script(u64),
}

impl Clock {
    fn now(&self) -> u64 {
        match self {
            Clock::Real(t) => t.elapsed().as_millis() as u64,
            Clock::Script(t) => *t,
        }
    }
}

/// A loaded table and what is drawn of it.
struct Play {
    engine: Engine,
    table: usize,
    side: Side,
    texts: [String; 2],
    /// The side panel's dots as last drawn, to see that they changed.
    side_was: Vec<u32>,
    grey: Vec<u8>,
    dots: Surface,
    show: Presenter,
    changed: Vec<usize>,
    /// The part of an engine's step that is still to come (ms).
    rest_ms: f32,
}

pub struct Game {
    pub settings: Settings,
    dir: std::path::PathBuf,
    tables: Vec<Table>,
    kind: Option<data::Kind>,
    play: Option<Play>,
    pub canvas: Canvas,
    pub over: Option<Over>,
    bar: Hits,
    hits: Hits,
    /// Where `over` stands on the canvas.
    over_at: Rect,
    /// The step the plunger is drawn at.
    knob: u8,
    clock: Clock,
}

fn presenter(clean: bool) -> Presenter {
    let opts = Options {
        rest: clean.then(|| Rest {
            foresee: Some(Foresee::default()),
            ..Rest::default()
        }),
        quick: Mode::Quick,
        ..Options::default()
    };
    let r = tusche::Rect::new(TABLE.x, TABLE.y, TABLE.w, TABLE.h);
    Presenter::new(r, PTILE as u32, PACE, opts)
}

impl Play {
    fn new(engine: Engine, settings: &Settings) -> Play {
        let layout = engine.layout();
        let side = {
            let (screen, stride) = engine.screen();
            Side::new(screen, stride, &layout)
        };
        Play {
            engine,
            table: layout.table,
            side,
            texts: Default::default(),
            side_was: Vec::new(),
            grey: vec![0; W * H],
            dots: dots::surface(settings.light),
            show: presenter(settings.clean),
            changed: Vec::new(),
            rest_ms: 0.0,
        }
    }

    /// Run the engine on by `ms`.
    fn run(&mut self, ms: u64) {
        let t = self.rest_ms + ms.min(CATCH_UP_MS) as f32;
        let steps = (t / STEP_MS) as u32;
        self.rest_ms = t - steps as f32 * STEP_MS;
        if steps > 0 {
            self.engine.run(steps);
        }
    }

    fn look(&mut self) {
        let drawn = self.engine.drawn();
        let (screen, stride) = self.engine.screen();
        dots::table(screen, stride, self.table, &drawn, &mut self.grey);
        self.dots.look(&self.grey, &mut self.changed);
        for &i in &self.changed {
            self.show.mark(i);
        }
    }

    /// Does the side panel show something new?
    fn side_changed(&mut self) -> bool {
        let texts = [self.engine.text(0), self.engine.text(1)];
        let (screen, stride) = self.engine.screen();
        let now = || screen.chunks_exact(stride).flat_map(|r| &r[self.table..]);
        if texts == self.texts && now().eq(&self.side_was) {
            return false;
        }
        self.side_was.clear();
        let new: Vec<u32> = now().copied().collect();
        self.side_was = new;
        self.texts = texts;
        true
    }

    /// The table's dots as they are, into the canvas.
    fn blit(&mut self, c: &mut Canvas) {
        let w = c.width as usize;
        for i in 0..self.dots.grid().len() {
            self.dots
                .blit(i, &mut c.pixels, w, (TABLE.x as usize, TABLE.y as usize));
        }
    }
}

impl Game {
    pub fn new(cx: &mut Ctx) -> Game {
        let dir = cx.env().data.clone();
        let sim = cx.platform_mut().name == "sim";
        Game {
            settings: Settings::load(&dir),
            dir,
            tables: Vec::new(),
            kind: None,
            play: None,
            canvas: Canvas::new(SW as u32, SH as u32),
            over: None,
            bar: Vec::new(),
            hits: Vec::new(),
            over_at: Rect::default(),
            knob: 0,
            clock: if sim {
                Clock::Script(0)
            } else {
                Clock::Real(Instant::now())
            },
        }
    }

    fn state(&self) -> State {
        self.play
            .as_ref()
            .map_or(State::default(), |p| p.engine.state())
    }

    fn scores(&self) -> Vec<Score> {
        self.play.as_ref().map_or(Vec::new(), |p| p.engine.scores())
    }

    fn keep_scores(&self) {
        if let Some(kind) = self.kind {
            data::save_scores(&self.dir, kind, &self.scores());
        }
    }

    /// The name of the score at `place`, from the dialog.
    pub fn name_score(&mut self, place: usize, name: &str) {
        let mut list = self.scores();
        if let (Some(s), Some(p)) = (list.get_mut(place), &mut self.play) {
            s.name = name.trim().to_string();
            p.engine.set_scores(&list);
        }
        self.settings.name = name.trim().to_string();
        self.settings.save(&self.dir);
        self.keep_scores();
    }

    /// The OK button of the dialog that is open.
    pub fn ok(&self) -> Option<Rect> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.1 == Act::Close)
            .map(|h| h.0)
    }

    pub fn score_name(&self, place: usize) -> String {
        self.scores()
            .get(place)
            .map_or(String::new(), |s| s.name.clone())
    }

    /// Find the tables and start the one played last, or say what is missing.
    fn load(&mut self, cx: &mut Ctx) {
        self.play = None;
        self.kind = None;
        let roots = [cx.env().data.join("tables"), cx.env().books.clone()];
        let (tables, bad) = data::find(&roots);
        self.tables = tables;
        let table = self
            .tables
            .iter()
            .find(|t| Some(t.kind) == self.settings.table)
            .or(self.tables.first())
            .cloned();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos() ^ d.as_secs() as u32);
        let engine = table.as_ref().and_then(|t| Engine::start(t, seed));
        self.over = match (engine, &table) {
            (Some(mut e), Some(t)) => {
                e.set_scores(&data::load_scores(&self.dir, t.kind));
                e.new_game(self.settings.players);
                // The first picture.
                e.run(1);
                self.kind = Some(t.kind);
                let mut p = Play::new(e, &self.settings);
                p.look();
                p.dots.draw_all();
                p.side_changed();
                self.play = Some(p);
                // How it is played on a reader is said once.
                (!self.dir.join("settings.txt").exists()).then_some(Over::Controls)
            }
            (None, Some(t)) => Some(Over::NoData(format!(
                "{} is damaged, or not a table this engine knows.",
                t.path.file_name().unwrap_or_default().to_string_lossy()
            ))),
            _ => Some(Over::NoData(match bad.first() {
                Some(f) => format!("{f} is not whole: copy it again."),
                None => String::new(),
            })),
        };
        self.settings.save(&self.dir);
    }

    /// Draw everything into the canvas.
    pub fn compose(&mut self, cx: &mut Ctx) {
        let state = self.state();
        let scores = self.scores();
        let (c, t) = (&mut self.canvas, cx.text_mut());
        c.fill(PAPER);
        c.fill_rect(TABLE, INK);
        if let Some(p) = &mut self.play {
            let (screen, stride) = p.engine.screen();
            let greys = self.settings.light.greys();
            p.side.draw(c, t, screen, stride, &greys, &p.texts);
            p.blit(c);
        } else {
            c.fill_rect(SIDE, INK);
        }
        gui::draw_column(c);
        if self.play.is_some() {
            for i in Input::ALL {
                gui::draw_bump(c, i, false);
            }
            gui::draw_plunger(c, t, self.knob);
        }
        let open = match self.over {
            Some(Over::Menu(m)) => Some(m),
            _ => None,
        };
        self.bar = gui::draw_bar(c, t, self.play.as_ref().map(|_| state), open);
        self.hits.clear();
        self.over_at = Rect::default();
        if let Some(over) = &self.over {
            let shown = Shown {
                settings: &self.settings,
                tables: &self.tables,
                kind: self.kind,
                state,
                scores: &scores,
            };
            (self.over_at, self.hits) = gui::draw_over(c, t, over, &shown);
        }
    }

    fn present(&self, cx: &mut Ctx, rect: Rect, waveform: Waveform) -> bool {
        let r = Refresh {
            rect,
            waveform,
            full: false,
        };
        let display = &mut cx.platform_mut().display;
        rect.is_empty() || display.present(&self.canvas.frame(), &[r]).is_ok()
    }

    /// Draw everything again and send what differs, in greys.
    fn renew(&mut self, cx: &mut Ctx) {
        let was = self.canvas.pixels.clone();
        self.compose(cx);
        let r = differs(&was, &self.canvas.pixels, SW as usize);
        self.present(cx, r, Waveform::Gl16);
        self.presented();
    }

    fn whole(&mut self, cx: &mut Ctx, waveform: Waveform) {
        self.compose(cx);
        self.present(cx, Rect::new(0, 0, SW as u32, SH as u32), waveform);
        self.presented();
    }

    /// The panel has the canvas; tiles that still wait to be drawn are asked for again.
    fn presented(&mut self) {
        if let Some(p) = &mut self.play {
            p.show.redrawn(&tusche::Frame {
                pixels: &self.canvas.pixels,
                width: SW as usize,
                height: SH as usize,
            });
            for i in 0..p.dots.grid().len() {
                if p.dots.pending(i) {
                    p.show.mark(i);
                }
            }
        }
    }

    /// The side panel and the bar, if they changed: sent as one piece each.
    fn renew_side(&mut self, cx: &mut Ctx, bar_was: State) {
        let state = self.state();
        let Some(p) = &mut self.play else { return };
        let side = p.side_changed();
        if !side && state == bar_was {
            return;
        }
        let top = SW as usize * TABLE.y as usize;
        let was = self.canvas.pixels[..top].to_vec();
        if side {
            let (screen, stride) = p.engine.screen();
            let greys = self.settings.light.greys();
            p.side.draw(
                &mut self.canvas,
                cx.text_mut(),
                screen,
                stride,
                &greys,
                &p.texts,
            );
        }
        self.bar = gui::draw_bar(&mut self.canvas, cx.text_mut(), Some(state), None);
        let r = differs(&was, &self.canvas.pixels[..top], SW as usize);
        self.present(cx, r, Waveform::Gl16);
    }

    /// Stop a game that is being played, with nothing on the table hurried: the player's
    /// hands or eyes are elsewhere.
    fn hold(&mut self) {
        let state = self.state();
        if self.over.is_some() || !state.playing || state.paused || state.demo {
            return;
        }
        if let Some(p) = &mut self.play {
            p.engine.pause();
            p.look();
            p.side_changed();
            self.over = Some(Over::Paused);
        }
    }

    fn act(&mut self, cx: &mut Ctx, act: Act) -> Option<End> {
        self.over = None;
        let play = self.play.as_mut();
        match act {
            Act::Open(m) => self.over = Some(Over::Menu(m)),
            Act::Close => {}
            Act::Exit => return Some(End::Exit),
            Act::Controls => self.over = Some(Over::Controls),
            Act::Topics => self.over = Some(Over::Topics),
            Act::About => self.over = Some(Over::About),
            Act::Scores => {
                self.over = Some(Over::Scores {
                    new: None,
                    edit: None,
                })
            }
            Act::ClearScores => {
                if let Some(p) = play {
                    p.engine.set_scores(&[]);
                }
                self.keep_scores();
                self.over = Some(Over::Scores {
                    new: None,
                    edit: None,
                });
            }
            Act::NewGame => {
                if let Some(p) = play {
                    p.engine.new_game(self.settings.players);
                }
            }
            Act::Launch => {
                if let Some(p) = play {
                    p.engine.launch();
                }
            }
            Act::Pause => {
                if let Some(p) = play.filter(|p| p.engine.state().playing) {
                    p.engine.pause();
                }
            }
            Act::Demo => {
                if let Some(p) = play {
                    p.engine.demo();
                }
            }
            // As on the PC: another number of players begins a new game.
            Act::Players(n) => {
                self.settings.players = n;
                self.settings.save(&self.dir);
                if let Some(p) = play {
                    p.engine.new_game(n);
                }
            }
            Act::Table(kind) => {
                if Some(kind) != self.kind {
                    self.settings.table = Some(kind);
                    self.load_shown(cx);
                }
            }
            Act::LookAgain => self.load_shown(cx),
            Act::Light => {
                self.settings.light = self.settings.light.next();
                self.settings.save(&self.dir);
                if let Some(p) = play {
                    p.dots.set_greys(self.settings.light.greys());
                    p.dots.draw_all();
                }
                self.over = Some(Over::Menu(Menu::Options));
            }
            Act::Clean => {
                self.settings.clean = !self.settings.clean;
                self.settings.save(&self.dir);
                if let Some(p) = play {
                    p.show = presenter(self.settings.clean);
                }
                self.over = Some(Over::Menu(Menu::Options));
            }
        }
        if self.over.is_none() && self.state().paused {
            self.over = Some(Over::Paused);
        }
        // What the engine has now to say (paused, a new game) is on the panel at once.
        if let Some(p) = &mut self.play {
            p.look();
            p.side_changed();
        }
        self.renew(cx);
        None
    }

    fn load_shown(&mut self, cx: &mut Ctx) {
        self.compose(cx);
        gui::draw_loading(&mut self.canvas, cx.text_mut());
        self.present(cx, TABLE, Waveform::Gl16);
        self.load(cx);
    }
}

/// The rectangle in which two pictures differ.
fn differs(a: &[u8], b: &[u8], w: usize) -> Rect {
    let (mut x0, mut x1, mut y0, mut y1) = (w, 0, usize::MAX, 0);
    for (y, (a, b)) in a.chunks_exact(w).zip(b.chunks_exact(w)).enumerate() {
        if a == b {
            continue;
        }
        y0 = y0.min(y);
        y1 = y + 1;
        x0 = x0.min(a.iter().zip(b).position(|(a, b)| a != b).unwrap_or(w));
        x1 = x1.max(
            a.iter()
                .zip(b)
                .rposition(|(a, b)| a != b)
                .map_or(0, |x| x + 1),
        );
    }
    if x1 <= x0 {
        return Rect::default();
    }
    Rect::new(x0 as i32, y0 as i32, (x1 - x0) as u32, (y1 - y0) as u32)
}

/// A key of a USB keyboard (evdev code) that works the table: the PC's own, and the arrows.
fn table_key(code: u16) -> Option<Input> {
    Some(match code {
        44 | 105 => Input::Left,
        53 | 106 => Input::Right,
        57 | 108 => Input::Plunger,
        45 => Input::BumpLeft,
        52 => Input::BumpRight,
        103 => Input::BumpUp,
        _ => return None,
    })
}

#[derive(Default)]
struct Held {
    touches: Vec<(u32, Input)>,
    /// The finger on the plunger, and how far it pulls.
    pull: Option<(u32, f32)>,
    /// It let go with the plunger this far down, which the table has yet to hear.
    let_go: Option<f32>,
    /// The table's plunger is held for a finger.
    pulled: bool,
    keys: u32,
    sent: u32,
}

impl Held {
    fn bits(&self) -> u32 {
        self.touches.iter().fold(self.keys, |a, t| a | t.1.bit())
    }
    /// All hands off the table. What was `sent` is still to be taken back.
    fn off(&mut self) {
        self.touches.clear();
        self.pull = None;
        self.let_go = None;
        self.keys = 0;
    }
    fn key(&mut self, i: Input, down: bool) {
        if down {
            self.keys |= i.bit();
        } else {
            self.keys &= !i.bit();
        }
    }
}

/// A finger on something that acts when it is let go there.
struct Press {
    id: u32,
    act: Act,
    /// Empty: anywhere but on the open menu.
    on: Rect,
}

/// Does this touch end the gesture that opens Rosie's quick settings? (She sees it too, and
/// stops the app while they are up.)
fn opens_quick(rec: &mut Recognizer, e: &Event) -> bool {
    rec.feed(e).iter().any(|g| match *g {
        Gesture::Tap { y, .. } => y < SKY.bottom(),
        Gesture::Swipe {
            dir: Dir::Down, y, ..
        } => y < QUICK_EDGE,
        _ => false,
    })
}

fn sleep(cx: &mut Ctx) {
    let p = cx.platform_mut();
    let _ = p.display.wait_idle(Duration::from_secs(2));
    if let Some(p) = p.power.as_mut() {
        for _ in 0..5 {
            if p.suspend().is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

/// Play until the player leaves or a score needs a name. `shown`: the panel already has the
/// canvas (the name dialog just closed).
pub fn run(game: &mut Game, cx: &mut Ctx, shown: bool) -> End {
    let end = play(game, cx, shown);
    let _ = cx.platform_mut().display.wait_idle(Duration::from_secs(2));
    cx.platform_mut().display.game_mode(false);
    end
}

fn play(g: &mut Game, cx: &mut Ctx, shown: bool) -> End {
    let quick = if cx.platform_mut().display.caps().fast {
        Waveform::Fast
    } else {
        Waveform::A2
    };
    if shown {
        g.presented();
    } else {
        g.compose(cx);
        gui::draw_loading(&mut g.canvas, cx.text_mut());
        g.present(cx, Rect::new(0, 0, SW as u32, SH as u32), Waveform::Gl16);
        g.load(cx);
        g.whole(cx, Waveform::Gc16);
    }
    cx.platform_mut().display.game_mode(true);

    let mut held = Held::default();
    let mut last = g.clock.now();
    let mut next_look = last;
    let mut next_side = last;
    let mut over_since: Option<u64> = None;
    let mut bar = g.state();
    let mut press: Option<Press> = None;
    let mut gesture = Recognizer::new();
    let mut next_knob = last;
    let mut woke = last;
    loop {
        let state = g.state();
        // Nothing moves: a menu, a pause, a game long over. Wait for a touch.
        let now = g.clock.now();
        if state.playing {
            over_since = None;
        } else {
            over_since.get_or_insert(now);
        }
        let since = over_since;
        let live = |g: &Game| {
            g.over.is_none()
                && g.play.is_some()
                && !g.state().paused
                && since.is_none_or(|t| g.clock.now() < t + SHOW_MS)
        };
        let resting = g.play.as_ref().is_none_or(|p| p.show.at_rest());
        let wait = if live(g) {
            next_look.saturating_sub(now)
        } else if resting || g.over.is_some() {
            60_000
        } else {
            20
        };
        // Rosie stops the app while her quick settings are over it.
        let mut stopped = now > woke + STOPPED_MS;
        let events = cx
            .platform_mut()
            .input
            .poll(Some(Duration::from_millis(wait.max(1))))
            .unwrap_or_default();
        woke = g.clock.now();
        stopped |= woke > now + wait + STOPPED_MS;
        if let Clock::Script(_) = g.clock {
            stopped = false;
            if events.is_empty() {
                return End::ScriptEnd;
            }
            // The script's clock jumps from event to event: the table is run through the
            // time up to these, looked at as often as on the reader.
            let t = events.iter().map(|e| e.time_ms()).max().unwrap_or(0);
            while next_look <= t {
                g.clock = Clock::Script(next_look);
                if live(g) {
                    if let Some(end) = look(g, cx, &mut last, &mut next_side, &mut bar) {
                        return end;
                    }
                    flush(g, cx, quick);
                } else {
                    last = next_look;
                }
                next_look += LOOK_MS;
            }
            g.clock = Clock::Script(t.max(g.clock.now()));
            woke = g.clock.now();
        }

        let was_live = live(g);
        let mut act = None;
        let mut slept = false;
        // The player went to the quick settings.
        let mut away = stopped;
        let mut dropped = false;
        let mut letters = String::new();
        for e in events {
            if matches!(e, Event::Touch { id, .. } if id != u32::MAX) {
                away |= opens_quick(&mut gesture, &e);
            }
            match e {
                // (No finger: the runtime's own.)
                Event::Touch { id: u32::MAX, .. } => {}
                Event::Touch {
                    id, phase, x, y, ..
                } => match phase {
                    TouchPhase::Down => {
                        held.touches.retain(|t| t.0 != id);
                        let over = g.over.is_some();
                        let on = |h: &Hits| h.iter().find(|(r, _)| r.contains(x, y)).copied();
                        let mut new = on(&g.hits).or_else(|| {
                            // A dialog is answered first; beside a menu, it closes.
                            match g.over {
                                None | Some(Over::Menu(_) | Over::Paused) => on(&g.bar),
                                _ => on(&g.bar).filter(|h| h.1 == Act::Exit),
                            }
                        });
                        if new.is_none() && !SKY.contains(x, y) && !g.over_at.contains(x, y) {
                            new = match g.over {
                                Some(Over::Menu(_)) => Some((Rect::default(), Act::Close)),
                                // The whole table goes on with a game that waits.
                                Some(Over::Paused) if TABLE.contains(x, y) => {
                                    Some((Rect::default(), Act::Pause))
                                }
                                _ => None,
                            };
                        }
                        match new {
                            // Shown pressed at once; done when the finger lets go of it, so
                            // that a swipe from the top edge across the bar does nothing.
                            Some((on, act)) if press.is_none() => {
                                g.canvas.invert_rect(on);
                                g.present(cx, on, Waveform::A2);
                                press = Some(Press { id, act, on });
                            }
                            Some(_) => {}
                            None if over => {}
                            None => match gui::hit(x, y) {
                                Some(Input::Plunger) if held.pull.is_none() => {
                                    held.pull = Some((id, gui::pull_at(y)));
                                    held.let_go = None;
                                }
                                Some(Input::Plunger) | None => {}
                                Some(i) => held.touches.push((id, i)),
                            },
                        }
                    }
                    TouchPhase::Move => {
                        if let Some(p) = held.pull.as_mut().filter(|p| p.0 == id) {
                            // It has the knob, wherever it goes sideways.
                            p.1 = gui::pull_at(y);
                        }
                        // A finger slides from flipper to flipper, not onto a button.
                        if let Some(t) = held.touches.iter_mut().find(|t| t.0 == id) {
                            if let (None, Some(i)) = (gui::button(t.1), gui::hit(x, y)) {
                                if gui::button(i).is_none() {
                                    t.1 = i;
                                }
                            }
                        }
                    }
                    TouchPhase::Up => {
                        held.touches.retain(|t| t.0 != id);
                        if held.pull.take_if(|p| p.0 == id).is_some() {
                            held.let_go = Some(gui::pull_at(y));
                        }
                        if let Some(p) = press.take_if(|p| p.id == id) {
                            let there = match p.on.is_empty() {
                                true => {
                                    !SKY.contains(x, y) && !g.over_at.contains(x, y)
                                        || g.over == Some(Over::Paused)
                                }
                                false => p.on.contains(x, y),
                            };
                            if there {
                                act = act.or(Some(p.act));
                            } else {
                                dropped = true;
                            }
                        }
                    }
                },
                Event::Key { key, down, .. } => match key {
                    // The page keys under the screen are the flippers.
                    Key::PageBack => held.key(Input::Left, down),
                    Key::PageForward => held.key(Input::Right, down),
                    Key::Enter => held.key(Input::Plunger, down),
                    Key::Menu | Key::Back if down => {
                        act = Some(match (&g.over, g.play.is_some()) {
                            (None | Some(Over::Paused), _) => Act::Open(Menu::Game),
                            (Some(_), true) => Act::Close,
                            (Some(_), false) => Act::Exit,
                        })
                    }
                    Key::Home if down => return End::Exit,
                    Key::Power if down => slept = true,
                    _ => {}
                },
                Event::Typed {
                    code,
                    down,
                    repeat: false,
                    ch,
                    ..
                } => {
                    if let Some(i) = table_key(code) {
                        held.key(i, down);
                    }
                    if down {
                        match code {
                            1 if !matches!(g.over, None | Some(Over::Paused))
                                && g.play.is_some() =>
                            {
                                act = Some(Act::Close)
                            }
                            1 => act = Some(Act::Exit),
                            60 => act = Some(Act::NewGame),
                            61 => act = Some(Act::Pause),
                            66 => act = Some(Act::Controls),
                            _ => letters.extend(ch),
                        }
                    }
                }
                _ => {}
            }
        }
        if g.play.is_none() && !matches!(act, None | Some(Act::Exit | Act::LookAgain)) {
            act = None;
        }
        // The fingers that leave now are not seen to.
        if slept || away {
            held.off();
            dropped |= press.take().is_some();
            act = act.filter(|a| !away || *a == Act::Exit);
        }
        if stopped {
            gesture = Recognizer::new();
        }
        // The table only hears of the hands while it plays.
        let hands = g.over.is_none() && act.is_none();
        let bits = if hands { held.bits() } else { 0 };
        let turned = bits ^ held.sent;
        if turned != 0 {
            let mut list = Vec::new();
            for i in Input::ALL.into_iter().filter(|i| turned & i.bit() != 0) {
                let down = bits & i.bit() != 0;
                if let Some(p) = &mut g.play {
                    p.engine.input(i, down);
                }
                if let Some(rect) = gui::button(i).filter(|_| i != Input::Plunger) {
                    gui::draw_bump(&mut g.canvas, i, down);
                    list.push(Refresh {
                        rect,
                        waveform: Waveform::A2,
                        full: false,
                    });
                }
            }
            if !list.is_empty() {
                let _ = cx.platform_mut().display.present(&g.canvas.frame(), &list);
            }
            held.sent = bits;
        }
        if !hands {
            held.pull = None;
            held.let_go = None;
        }
        let mut flew = false;
        if let Some(p) = &mut g.play {
            // Said at every look, not only when the finger moves: the engine may just have
            // put the plunger back from the last ball.
            if let Some((_, pull)) = held.pull {
                p.engine.pull(pull);
                held.pulled = true;
            } else if held.pulled || held.let_go.is_some() {
                // Let go: the ball goes. The finger was taken off it: eased back.
                p.engine.pull(held.let_go.take().unwrap_or(0.0));
                p.engine.input(Input::Plunger, false);
                held.pulled = false;
                flew = true;
            }
            // The knob is under the finger, or where the engine has it (a key, the demo).
            let pull = held.pull.map_or_else(|| p.engine.pulled(), |p| p.1);
            let knob = if flew { 0 } else { gui::knob(pull) };
            let now = g.clock.now();
            if knob != g.knob && g.over.is_none() && (knob == 0 || now >= next_knob) {
                next_knob = now + KNOB_MS;
                g.knob = knob;
                gui::draw_plunger(&mut g.canvas, cx.text_mut(), knob);
                let rect = gui::button(Input::Plunger).unwrap_or_default();
                g.present(cx, rect, Waveform::A2);
            }
        }
        if let Some(p) = g.play.as_mut().filter(|_| was_live) {
            letters.chars().for_each(|c| p.engine.letter(c));
        }
        if away {
            g.hold();
        }
        if stopped {
            // Whatever Rosie left on the panel, and the panel's mode she may have changed.
            cx.platform_mut().display.game_mode(true);
            g.whole(cx, Waveform::Gl16);
        } else if (away || dropped) && act.is_none() {
            g.renew(cx);
        }
        if away {
            bar = g.state();
            last = g.clock.now();
            next_look = last;
        }
        if let Some(act) = act {
            if let Some(end) = g.act(cx, act) {
                return end;
            }
            bar = g.state();
            last = g.clock.now();
            next_look = last;
            if !bar.playing {
                over_since = Some(last);
            }
        }
        if slept {
            g.hold();
            g.renew(cx);
            sleep(cx);
            cx.platform_mut().display.game_mode(true);
            g.whole(cx, Waveform::Gc16);
            bar = g.state();
            last = g.clock.now();
            next_look = last;
        }
        let now = g.clock.now();
        if live(g) {
            if turned != 0 || flew || now >= next_look {
                if let Some(end) = look(g, cx, &mut last, &mut next_side, &mut bar) {
                    return end;
                }
                next_look = now + LOOK_MS;
            }
        } else {
            last = now;
        }
        if g.over.is_none() {
            flush(g, cx, quick);
        }
        if act.is_some() || slept || stopped {
            // (Reading a table or sleeping is not being stopped.)
            woke = g.clock.now();
        }
    }
}

/// Run the table to now and see what changed.
fn look(
    g: &mut Game,
    cx: &mut Ctx,
    last: &mut u64,
    next_side: &mut u64,
    bar: &mut State,
) -> Option<End> {
    let now = g.clock.now();
    let ms = now.saturating_sub(*last);
    *last = now;
    let p = g.play.as_mut()?;
    p.run(ms);
    if p.engine.state().broken {
        g.play = None;
        g.over = Some(Over::NoData(
            "The engine could not go on with this table: its data file lacks something.".into(),
        ));
        g.renew(cx);
        return None;
    }
    p.look();
    if let Some(place) = p.engine.new_score().filter(|p| *p < PLACES) {
        // Kept under the engine's name for the player until another is given.
        g.keep_scores();
        return Some(End::Name(place));
    }
    if now >= *next_side {
        *next_side = now + SIDE_MS;
        g.renew_side(cx, *bar);
        *bar = g.state();
    }
    None
}

/// Send the tiles of the table that are due.
fn flush(g: &mut Game, cx: &mut Ctx, quick: Waveform) {
    let now = g.clock.now();
    let Some(p) = &mut g.play else { return };
    let dots = &mut p.dots;
    let mut panel = tusche_rosie::Display::new(cx, quick);
    let at = (TABLE.x as usize, TABLE.y as usize);
    p.show.flush(
        now,
        &mut panel,
        &mut g.canvas.pixels,
        SW as usize,
        |i, _, _, pixels| {
            dots.draw(i);
            dots.blit(i, pixels, SW as usize, at);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_differs_is_found() {
        let a = vec![0u8; 100];
        assert!(differs(&a, &a, 10).is_empty());
        let mut b = a.clone();
        b[23] = 1;
        b[57] = 1;
        assert_eq!(differs(&a, &b, 10), Rect::new(3, 2, 5, 4));
    }

    #[test]
    fn rosies_quick_settings_are_seen_to_open() {
        // From `(x, y)` down by `dy`, or a tap.
        let go = |y: i32, dy: i32| {
            let mut rec = Recognizer::new();
            let touch = |phase, y, time_ms| Event::Touch {
                id: 1,
                phase,
                x: 500,
                y,
                time_ms,
            };
            let down = opens_quick(&mut rec, &touch(TouchPhase::Down, y, 0));
            assert!(!down, "only when the finger lifts");
            opens_quick(&mut rec, &touch(TouchPhase::Up, y + dy, 80))
        };
        assert!(go(20, 0) && go(5, 300) && go(90, 300));
        // The bar's buttons, and a flipper's finger that slides.
        assert!(!go(72, 0) && !go(500, 300) && !go(20, 40));
    }

    #[test]
    fn a_hand_holds_what_it_touches() {
        let mut h = Held::default();
        h.touches.push((1, Input::Left));
        h.key(Input::Right, true);
        assert_eq!(h.bits(), Input::Left.bit() | Input::Right.bit());
        h.key(Input::Right, false);
        h.touches.clear();
        assert_eq!(h.bits(), 0);
        assert_eq!(table_key(44), Some(Input::Left));
    }
}
