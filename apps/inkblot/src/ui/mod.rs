//! The app: state, messages and what each one does. Screens are in `views`.

pub mod demo;
mod views;
pub mod widgets;

use std::path::PathBuf;
use std::time::Duration;

use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::El;
use rosie_app::{AppEnv, Ctx, Flow, RosieApp};

use crate::blot;
use crate::grid::{Bits, Board, Line, Mark, Picture};
use crate::puzzles;
use crate::solve;
use crate::store::{BlotRound, Save};

/// 2024-01-01T00:00:00Z. A device clock before this was never set, and the day is not known.
const CLOCK_SET: i64 = 1_704_067_200;
/// Until the day is known, look soon; then only to notice midnight.
const FIRST_TICK: Duration = Duration::from_millis(250);
const TICK: Duration = Duration::from_secs(30);
/// Steps that can be undone.
const UNDO: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Gallery,
    Play,
    Help,
}

/// Which puzzle is on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// Index into [`puzzles::all`].
    Picture(usize),
    Daily,
    Blot,
}

/// Where a hint points, and what a second press on Hint does there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hint {
    pub line: Line,
    /// Marks that are wrong (then nothing else is said), or to be made.
    wrong: Bits,
    black: Bits,
    white: Bits,
}

impl Hint {
    pub fn text(&self) -> String {
        let l = self.line.name();
        if self.wrong != 0 {
            format!("{l} has a mistake. Press Hint again to clear it.")
        } else if self.black != 0 {
            format!("{l} can go on. Press Hint again to see how.")
        } else {
            format!("{l} has squares to cross out. Press Hint again to do it.")
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Home key: leave.
    Quit,
    Back,
    Gallery,
    Open(usize),
    Daily,
    /// Go on with the blot, or start one.
    Blot,
    NextBlot,
    Help,
    /// 0 fills with a tap, 1 crosses out.
    Tool(usize),
    Tap(usize),
    /// The other tool on this square.
    Long(usize),
    /// Cross out what is left of a line that has all its black squares.
    CrossLine(Line),
    Undo,
    Hint,
    Again,
    /// The day became known, or changed.
    Changed,
}

/// A puzzle being played.
pub struct Round {
    pub which: Which,
    pub picture: Picture,
    pub board: Board,
    pub over: bool,
    pub hint: Option<Hint>,
    undo: Vec<Board>,
}

pub struct InkApp {
    data: PathBuf,
    pub save: Save,
    pub screen: Screen,
    pub round: Option<Round>,
    /// A tap crosses out instead of filling.
    pub crossing: bool,
    /// Today (days since 1970-01-01, local); `None` while unknown or the clock is not set.
    pub today: Option<i64>,
    /// The clock has been read (it cannot be before the first tick or message).
    pub clock_read: bool,
    /// Tests and demo scenes: today is this day, whatever the clock says.
    fixed_day: Option<Option<i64>>,
}

impl InkApp {
    pub fn new(env: &AppEnv) -> InkApp {
        InkApp {
            save: Save::load(&env.data.join("state.json")),
            data: env.data.clone(),
            screen: Screen::Home,
            round: None,
            crossing: false,
            today: None,
            clock_read: false,
            fixed_day: None,
        }
    }

    /// Today is `day` (`None`: the clock is not set), whatever the clock says.
    pub fn fix_day(&mut self, day: Option<i64>) {
        self.fixed_day = Some(day);
        self.today = day;
        self.clock_read = true;
    }

    /// Read the day from the clock. True when it changed.
    fn read_clock(&mut self, cx: &mut Ctx) -> bool {
        let day = match self.fixed_day {
            Some(d) => d,
            None => {
                let clock = &cx.platform_mut().clock;
                let unix = clock.unix();
                (unix >= CLOCK_SET)
                    .then(|| (unix + i64::from(clock.utc_offset())).div_euclid(86_400))
            }
        };
        let changed = !self.clock_read || day != self.today;
        self.today = day;
        self.clock_read = true;
        changed
    }

    fn persist(&self) {
        self.save.save(&self.data.join("state.json"));
    }

    /// Today's blot, if it was started.
    pub fn todays(&self) -> Option<&BlotRound> {
        self.save
            .daily
            .as_ref()
            .filter(|r| r.day.is_some() && r.day == self.today)
    }

    /// The blot "Ink blots" goes on with.
    pub fn blot_going(&self) -> Option<&BlotRound> {
        self.save.blot.as_ref().filter(|r| !r.solved)
    }

    /// The seed of the blot on the board.
    pub fn seed(&self) -> Option<u64> {
        match self.round.as_ref()?.which {
            Which::Picture(_) => None,
            Which::Daily => self.save.daily.as_ref().map(|r| r.seed),
            Which::Blot => self.save.blot.as_ref().map(|r| r.seed),
        }
    }

    /// Put a puzzle on the board as it was left.
    pub fn open(&mut self, which: Which) -> Flow {
        let (picture, marks) = match which {
            Which::Picture(i) => {
                let Some((name, p)) = puzzles::all().get(i) else {
                    return Flow::Stay;
                };
                (
                    p.clone(),
                    self.save.pictures.get(*name).map(|r| r.marks.clone()),
                )
            }
            Which::Daily | Which::Blot => {
                let r = if which == Which::Daily {
                    &self.save.daily
                } else {
                    &self.save.blot
                };
                let Some(r) = r else { return Flow::Stay };
                (blot::blot(r.seed), Some(r.marks.clone()))
            }
        };
        let board = marks
            .and_then(|m| Board::from_text(&m, picture.size))
            .unwrap_or_else(|| Board::new(picture.size));
        self.round = Some(Round {
            which,
            over: board.solves(&picture),
            picture,
            board,
            hint: None,
            undo: Vec::new(),
        });
        self.crossing = false;
        self.screen = Screen::Play;
        Flow::Redraw(Change::Screen)
    }

    /// Keep the board as it is now; count it when it was just solved.
    fn keep(&mut self) {
        let Some(r) = &self.round else { return };
        let (marks, over) = (r.board.to_text(), r.over);
        match r.which {
            Which::Picture(i) => {
                let e = self
                    .save
                    .pictures
                    .entry(puzzles::all()[i].0.to_string())
                    .or_default();
                e.marks = marks;
                e.solved |= over;
            }
            which => {
                let (slot, count) = match which {
                    Which::Daily => (&mut self.save.daily, &mut self.save.dailies_solved),
                    _ => (&mut self.save.blot, &mut self.save.blots_solved),
                };
                if let Some(b) = slot {
                    b.marks = marks;
                    if over && !b.solved {
                        b.solved = true;
                        *count += 1;
                    }
                }
            }
        }
        self.persist();
    }

    /// Change the board with `f`; the step can be undone.
    fn step(&mut self, f: impl FnOnce(&mut Board)) -> Flow {
        let Some(r) = self.round.as_mut().filter(|r| !r.over) else {
            return Flow::Stay;
        };
        let before = r.board.clone();
        f(&mut r.board);
        let hinted = r.hint.take().is_some();
        if r.board == before {
            return if hinted {
                Flow::Redraw(Change::Content)
            } else {
                Flow::Stay
            };
        }
        if r.undo.len() == UNDO {
            r.undo.remove(0);
        }
        r.undo.push(before);
        r.over = r.board.solves(&r.picture);
        let over = r.over;
        self.keep();
        Flow::Redraw(if over {
            Change::Screen
        } else {
            Change::Content
        })
    }

    fn mark(&mut self, i: usize, long: bool) -> Flow {
        let mark = if self.crossing != long {
            Mark::Cross
        } else {
            Mark::Black
        };
        self.step(|b| {
            if let Some(m) = b.marks.get_mut(i) {
                *m = match *m {
                    Mark::None => mark,
                    // Holding turns one mark into the other; a tap always wipes.
                    m if long && m != mark => mark,
                    _ => Mark::None,
                };
            }
        })
    }

    fn find_hint(r: &Round) -> Option<Hint> {
        let n = r.picture.size;
        let wrong = |l: Line| {
            (0..n)
                .filter(|i| {
                    let at = l.at(*i, n);
                    r.board.marks[at]
                        == if r.picture.black[at] {
                            Mark::Cross
                        } else {
                            Mark::Black
                        }
                })
                .fold(0, |b, i| b | 1 << i)
        };
        (0..n)
            .map(Line::Row)
            .find(|l| wrong(*l) != 0)
            .map(|line| Hint {
                line,
                wrong: wrong(line),
                black: 0,
                white: 0,
            })
            .or_else(|| {
                solve::next_step(&r.picture, &r.board).map(|(line, black, white)| Hint {
                    line,
                    wrong: 0,
                    black,
                    white,
                })
            })
    }

    fn hint(&mut self) -> Flow {
        let Some(r) = self.round.as_mut().filter(|r| !r.over) else {
            return Flow::Stay;
        };
        match r.hint {
            None => {
                r.hint = Self::find_hint(r);
                Flow::Redraw(Change::Content)
            }
            Some(h) => self.step(|b| {
                b.put(h.line, h.wrong, Mark::None);
                b.put(h.line, h.black, Mark::Black);
                b.put(h.line, h.white, Mark::Cross);
            }),
        }
    }

    pub fn can_undo(&self) -> bool {
        self.round
            .as_ref()
            .is_some_and(|r| !r.over && !r.undo.is_empty())
    }

    fn back(&mut self) -> Flow {
        self.screen = match self.screen {
            Screen::Home => return Flow::Exit(0),
            Screen::Play
                if matches!(
                    self.round.as_ref().map(|r| r.which),
                    Some(Which::Picture(_))
                ) =>
            {
                Screen::Gallery
            }
            _ => Screen::Home,
        };
        Flow::Redraw(Change::Screen)
    }

    fn next_blot(&mut self) -> Flow {
        self.save.blot = Some(BlotRound::new(blot::fresh_seed(), None));
        self.persist();
        self.open(Which::Blot)
    }
}

impl RosieApp for InkApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        self.read_clock(cx);
        match msg {
            Msg::Quit => Flow::Exit(0),
            Msg::Back => self.back(),
            Msg::Gallery => {
                self.screen = Screen::Gallery;
                Flow::Redraw(Change::Screen)
            }
            Msg::Help => {
                self.screen = Screen::Help;
                Flow::Redraw(Change::Screen)
            }
            Msg::Open(i) => self.open(Which::Picture(i)),
            Msg::Daily => {
                let Some(day) = self.today else {
                    return Flow::Stay;
                };
                if self.todays().is_none() {
                    self.save.daily = Some(BlotRound::new(blot::day_seed(day), Some(day)));
                    self.persist();
                }
                self.open(Which::Daily)
            }
            Msg::Blot if self.blot_going().is_some() => self.open(Which::Blot),
            Msg::Blot | Msg::NextBlot => self.next_blot(),
            Msg::Tool(i) => {
                self.crossing = i == 1;
                Flow::Redraw(Change::Content)
            }
            Msg::Tap(i) => self.mark(i, false),
            Msg::Long(i) => self.mark(i, true),
            Msg::CrossLine(l) => {
                let Some(r) = &self.round else {
                    return Flow::Stay;
                };
                if !r.board.meets(l, &r.picture.clue(l)) {
                    return Flow::Stay;
                }
                let blank = r.board.bits(l, Mark::None);
                self.step(|b| b.put(l, blank, Mark::Cross))
            }
            Msg::Undo => {
                let Some(r) = self.round.as_mut().filter(|r| !r.over) else {
                    return Flow::Stay;
                };
                let Some(b) = r.undo.pop() else {
                    return Flow::Stay;
                };
                r.board = b;
                r.hint = None;
                self.keep();
                Flow::Redraw(Change::Content)
            }
            Msg::Hint => self.hint(),
            Msg::Again => {
                let Some(r) = &mut self.round else {
                    return Flow::Stay;
                };
                r.board = Board::new(r.picture.size);
                r.over = false;
                r.undo.clear();
                self.keep();
                Flow::Redraw(Change::Screen)
            }
            Msg::Changed => Flow::Redraw(Change::Content),
        }
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            Key::Back => Some(Msg::Back),
            Key::Home => Some(Msg::Quit),
            // The page keys sit under the thumb: they change the tool.
            Key::PageForward | Key::PageBack
                if self.screen == Screen::Play && self.round.as_ref().is_some_and(|r| !r.over) =>
            {
                Some(Msg::Tool(usize::from(!self.crossing)))
            }
            _ => None,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        // The start screen says how today's blot stands.
        (self.read_clock(cx) && self.screen == Screen::Home).then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Never None: the SDK only keeps ticking an app that ticked from the start.
        Some(if self.clock_read { TICK } else { FIRST_TICK })
    }
}
