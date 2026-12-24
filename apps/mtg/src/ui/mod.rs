//! The app: state, messages and what each one does. Screens are in `views`.

pub mod demo;
mod views;
pub mod widgets;

use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::canvas::GreyImage;
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::{El, KeyPress, KeyboardState, PageSink};
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};

use crate::collection::{self, Collection, Export};
use crate::dice::{self, Kind, Rng, Roll};
use crate::game::{write_atomic, Game, MAX_PLAYERS, START_LIVES};
use crate::net::{Done, Job, Worker};
use crate::scryfall::{self, Card, Found, Ruling};

/// Cards kept in "Recent" (and readable offline).
const MAX_RECENT: usize = 20;
const MAX_UNDO: usize = 100;
const MAX_HISTORY: usize = 6;
const FAST_MS: u64 = 250;
const IDLE_MS: u64 = 1000;
/// How long a life change stays shown beside the total, and quick taps count as one change.
const DELTA: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Life,
    Dice,
    Cards,
    Collection,
    Keywords,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    /// A player's sheet: life, poison, commander damage, tax.
    Player(usize),
    Setup,
    /// What happened in this game.
    Log,
    /// ManaBox exports found on the device, to import one.
    Import,
    Card,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Nothing searched: recent cards are listed.
    Idle,
    Searching,
    Results,
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum Load<T> {
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

/// Parts of the card screen.
pub const SEG_TEXT: usize = 0;
pub const SEG_IMAGE: usize = 1;
pub const SEG_RULINGS: usize = 2;
pub const SEG_INFO: usize = 3;

/// The card being looked at.
pub struct Open {
    pub card: Card,
    pub seg: usize,
    /// Which side's picture is shown (double-faced cards).
    pub side: usize,
    pub rulings: Load<Vec<Ruling>>,
    pub image: Load<Rc<GreyImage>>,
    /// Copies of this card in the collection, and how many of them are foil.
    pub owned: (u32, u32),
    /// Address of the picture asked for.
    image_url: String,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Close,
    /// Home: save and leave.
    Quit,
    Back,
    Tab(usize),
    Life(usize, i32),
    OpenPlayer(usize),
    Poison(usize, i32),
    Casts(usize, i32),
    /// Commander damage to a player, from a seat.
    Commander(usize, usize, i32),
    Undo,
    Setup,
    Log,
    Glossary,
    /// Look for ManaBox exports.
    Import,
    /// Import the export with this index.
    ImportFile(usize),
    FilterFocus(usize),
    WordFocus(usize),
    WordClear,
    FilterClear,
    /// Open the collection entry with this index.
    OpenOwned(usize),
    ToggleLandscape,
    /// More or fewer dice in a roll.
    DiceCount(i32),
    SetPlayers(usize),
    SetStart(usize),
    ToggleFacing,
    NewGame,
    Roll(Kind),
    Focus(usize),
    Key(KeyPress),
    RunSearch,
    ClearSearch,
    OpenResult(usize),
    OpenRecent(usize),
    Seg(usize),
    TurnOver,
    Retry,
    WifiOn,
    PagePrev,
    PageNext,
    /// Something arrived from the worker.
    Changed,
    Redraw,
}

pub struct MtgApp {
    data: PathBuf,
    pub game: Game,
    undo: Vec<Game>,
    dirty: bool,
    pub tab: Tab,
    pub screen: Screen,
    setup_players: usize,
    setup_start: i32,
    rng: Rng,
    pub roll: Option<Roll>,
    rolls: u32,
    history: Vec<Roll>,
    /// Dice in a "roll several" roll.
    pub dice: u8,
    /// Life gained or lost per player in the last seconds, and when it last changed.
    pending: [Option<(i32, Instant)>; MAX_PLAYERS],
    last_change: Option<Instant>,
    /// Mana symbol pictures, and the symbols already asked for.
    pub symbols: widgets::Symbols,
    asked: HashSet<String>,
    pub owned: Rc<Collection>,
    /// Entries the filter lets through.
    shown: Rc<Vec<u32>>,
    pub filter: String,
    filter_cursor: usize,
    pub filter_open: bool,
    /// What the keyword tab is searched for.
    pub word: String,
    word_cursor: usize,
    pub word_open: bool,
    /// The keyword tab was reached from a card, and Back returns to it.
    from_card: bool,
    /// The card whose keywords the keyword tab is narrowed to, and those keywords.
    pub card_words: Option<(String, Vec<(&'static str, &'static str)>)>,
    /// Exports found for the import screen, and what the last import said.
    exports: Vec<Export>,
    pub import_note: Option<String>,
    /// The collection card being fetched, and why the last fetch failed.
    fetching: Option<String>,
    pub owned_note: Option<String>,
    books: PathBuf,
    pub query: String,
    cursor: usize,
    kb: KeyboardState,
    pub kb_open: bool,
    pub phase: Phase,
    /// The query the results (or the running search) are for.
    searched: String,
    pub found: Found,
    pub recent: Vec<Card>,
    pub open: Option<Open>,
    page: usize,
    sink: PageSink,
    worker: Worker,
    /// Sim: wait for the worker inside a tick (the sim's clock is virtual, threads are not).
    sim: bool,
}

impl MtgApp {
    pub fn new(env: &AppEnv, worker: Worker) -> MtgApp {
        let data = env.data.clone();
        let game = Game::load(&data.join("game.json"));
        let recent: Vec<Card> = std::fs::read(data.join("recent.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let owned = Collection::load(&data.join("collection.json"));
        let mut app = MtgApp {
            setup_players: game.players.len(),
            setup_start: game.start,
            game,
            undo: Vec::new(),
            dirty: false,
            tab: Tab::Life,
            screen: Screen::Main,
            rng: Rng::system(),
            roll: None,
            rolls: 0,
            history: Vec::new(),
            dice: 3,
            pending: [None; MAX_PLAYERS],
            last_change: None,
            symbols: Default::default(),
            asked: HashSet::new(),
            shown: Rc::new(owned.filter("")),
            owned: Rc::new(owned),
            filter: String::new(),
            filter_cursor: 0,
            filter_open: false,
            word: String::new(),
            word_cursor: 0,
            word_open: false,
            from_card: false,
            card_words: None,
            exports: Vec::new(),
            import_note: None,
            fetching: None,
            owned_note: None,
            books: env.books.clone(),
            query: String::new(),
            cursor: 0,
            kb: KeyboardState::default(),
            kb_open: false,
            phase: Phase::Idle,
            searched: String::new(),
            found: Found::default(),
            recent,
            open: None,
            page: 0,
            sink: Rc::new(Cell::new(None)),
            worker,
            sim: env.platform == "sim",
            data,
        };
        let costs: Vec<String> = app.recent.iter().map(Card::cost).collect();
        app.want_symbols(&costs);
        app
    }

    /// Ask for the pictures of the symbols in these texts that are not there yet.
    fn want_symbols(&mut self, texts: &[String]) {
        let mut syms: Vec<String> = Vec::new();
        for s in texts.iter().flat_map(|t| scryfall::symbols(t)) {
            if scryfall::symbol_url(s).is_some() && self.asked.insert(s.to_string()) {
                syms.push(s.to_string());
            }
        }
        if !syms.is_empty() {
            self.worker.request(Job::Symbols {
                syms,
                dir: self.data.join("sym"),
            });
        }
    }

    /// The life change to show beside player `i`'s total.
    pub fn delta(&self, i: usize) -> Option<i32> {
        self.pending.get(i).copied().flatten().map(|(d, _)| d)
    }

    pub fn from_env(env: &AppEnv) -> MtgApp {
        MtgApp::new(env, Worker::system())
    }

    /// Dice that roll the same way every time (tests, screenshots).
    pub fn seed_dice(&mut self, seed: u64) {
        self.rng = Rng::seeded(seed);
    }

    // ---------------------------------------------------------------- game

    /// Change the game, remembering how it was for Undo.
    fn play(&mut self, f: impl FnOnce(&mut Game)) -> Flow {
        let before = self.game.clone();
        let now = Instant::now();
        self.game.merge = self
            .last_change
            .is_some_and(|t| now.duration_since(t) < DELTA);
        f(&mut self.game);
        self.game.merge = false;
        if self.game == before {
            return Flow::Stay;
        }
        self.last_change = Some(now);
        for (i, p) in self.game.players.iter().enumerate() {
            let d = p.life - before.players.get(i).map_or(p.life, |b| b.life);
            if d != 0 && before.players.len() == self.game.players.len() {
                let sum = self.pending[i].map_or(0, |(s, _)| s) + d;
                self.pending[i] = (sum != 0).then_some((sum, now));
            }
        }
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.dirty = true;
        Flow::Redraw(Change::Content)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    fn save(&mut self) {
        if self.dirty {
            self.game.save(&self.data.join("game.json"));
            self.dirty = false;
        }
    }

    // ---------------------------------------------------------------- cards

    fn go(&mut self, screen: Screen) -> Flow {
        self.screen = screen;
        self.page = 0;
        self.sink.set(None);
        Flow::Redraw(Change::Screen)
    }

    fn run_search(&mut self) -> Flow {
        let q = self.query.trim().to_string();
        self.kb_open = false;
        self.page = 0;
        self.sink.set(None);
        if q.is_empty() {
            self.phase = Phase::Idle;
        } else {
            self.phase = Phase::Searching;
            self.searched = q.clone();
            self.worker.request(Job::Search(q));
        }
        Flow::Redraw(Change::Screen)
    }

    fn open_card(&mut self, card: Card) -> Flow {
        self.recent.retain(|c| c.id != card.id);
        self.recent.insert(0, card.clone());
        self.recent.truncate(MAX_RECENT);
        write_atomic(
            &self.data.join("recent.json"),
            &serde_json::to_vec(&self.recent).unwrap_or_default(),
        );
        let mut texts = vec![card.cost()];
        texts.extend(
            card.faces()
                .iter()
                .flat_map(|f| [f.mana_cost.clone(), f.oracle_text.clone()]),
        );
        self.want_symbols(&texts);
        let owned = self.owned.owned(card.name());
        self.open = Some(Open {
            card,
            seg: SEG_TEXT,
            side: 0,
            rulings: Load::Idle,
            image: Load::Idle,
            owned,
            image_url: String::new(),
        });
        self.load_part();
        self.go(Screen::Card)
    }

    /// Ask for what the shown part of the card needs, unless it is there or on its way.
    fn load_part(&mut self) {
        let Some(o) = self.open.as_mut() else { return };
        match o.seg {
            SEG_RULINGS if matches!(o.rulings, Load::Idle) => {
                o.rulings = Load::Loading;
                self.worker.request(Job::Rulings(o.card.id.clone()));
            }
            SEG_IMAGE | SEG_TEXT if matches!(o.image, Load::Idle) => {
                let imgs = o.card.images();
                let Some(img) = imgs.get(o.side.min(imgs.len().saturating_sub(1))) else {
                    o.image = Load::Failed("This card has no picture.".into());
                    return;
                };
                let url = if img.large.is_empty() {
                    img.normal.clone()
                } else {
                    img.large.clone()
                };
                let safe = !o.card.id.is_empty()
                    && o.card
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() || b == b'-');
                let name = if safe {
                    format!("{}-{}.jpg", o.card.id, o.side)
                } else {
                    "card.jpg".into()
                };
                o.image = Load::Loading;
                o.image_url = url.clone();
                self.worker.request(Job::Image {
                    url,
                    file: self.data.join("img").join(name),
                });
            }
            _ => {}
        }
    }

    fn take(&mut self, done: Done) {
        match done {
            Done::Search(q, r) => {
                if self.phase != Phase::Searching || q != self.searched {
                    return;
                }
                match r {
                    Ok(found) => {
                        let costs: Vec<String> = found.cards.iter().map(Card::cost).collect();
                        self.want_symbols(&costs);
                        self.found = found;
                        self.phase = Phase::Results;
                    }
                    Err(e) => self.phase = Phase::Failed(e.message()),
                }
            }
            Done::Card(id, r) => {
                if self.fetching.as_deref() != Some(id.as_str()) {
                    return;
                }
                self.fetching = None;
                match r {
                    Ok(card) => {
                        let _ = self.open_card(*card);
                    }
                    Err(e) => self.owned_note = Some(e.message()),
                }
            }
            Done::Rulings(id, r) => {
                if let Some(o) = self.open.as_mut().filter(|o| o.card.id == id) {
                    o.rulings = r.map_or_else(|e| Load::Failed(e.message()), Load::Ready);
                }
            }
            Done::Symbols(pics) => {
                let mut map = self.symbols.borrow_mut();
                for (s, img) in pics {
                    map.insert(s, Rc::new(img));
                }
            }
            Done::Image(url, r) => {
                if let Some(o) = self
                    .open
                    .as_mut()
                    .filter(|o| o.image_url == url && matches!(o.image, Load::Loading))
                {
                    o.image =
                        r.map_or_else(|e| Load::Failed(e.message()), |i| Load::Ready(Rc::new(i)));
                }
            }
        }
    }

    /// Whether a text field has the keyboard.
    pub fn typing(&self) -> bool {
        self.screen == Screen::Main
            && ((self.tab == Tab::Cards && self.kb_open)
                || (self.tab == Tab::Collection && self.filter_open)
                || (self.tab == Tab::Keywords && self.word_open))
    }

    fn refilter(&mut self) {
        self.shown = Rc::new(self.owned.filter(&self.filter));
        self.page = 0;
        self.sink.set(None);
    }

    pub fn shown(&self) -> Rc<Vec<u32>> {
        self.shown.clone()
    }

    pub fn exports(&self) -> &[Export] {
        &self.exports
    }

    pub fn is_fetching(&self) -> bool {
        self.fetching.is_some()
    }

    fn import(&mut self, i: usize) -> Flow {
        let Some(ex) = self.exports.get(i).cloned() else {
            return Flow::Stay;
        };
        let name = ex
            .path
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().to_string());
        let read = std::fs::read(&ex.path).map_err(|e| format!("The file could not be read: {e}."));
        match read.and_then(|b| Collection::from_manabox(&b, &name)) {
            Ok(c) => {
                c.save(&self.data.join("collection.json"));
                self.import_note = Some(format!(
                    "Imported {} cards ({} different) from {name}.",
                    collection::grouped(c.total()),
                    collection::grouped(c.different() as u64)
                ));
                self.owned = Rc::new(c);
                self.filter.clear();
                self.filter_cursor = 0;
                self.refilter();
                self.tab = Tab::Collection;
                self.go(Screen::Main)
            }
            Err(why) => {
                self.import_note = Some(why);
                Flow::Redraw(Change::Content)
            }
        }
    }

    fn pages(&self) -> usize {
        self.sink.get().map_or(1, |i| i.pages)
    }

    fn turn_page(&mut self, by: i32) -> Flow {
        let page = (self.page as i64 + by as i64).clamp(0, self.pages() as i64 - 1) as usize;
        if page == self.page {
            return Flow::Stay;
        }
        self.page = page;
        Flow::Redraw(Change::Content)
    }

    /// Whether the screen shown is a list that turns pages.
    fn paged(&self) -> bool {
        match self.screen {
            Screen::Card | Screen::Log | Screen::Import => true,
            Screen::Main => {
                matches!(self.tab, Tab::Cards | Tab::Collection | Tab::Keywords)
                    && !(self.tab == Tab::Cards && self.typing())
            }
            _ => false,
        }
    }

    fn back(&mut self) -> Flow {
        match self.screen {
            Screen::Card => {
                self.open = None;
                self.go(Screen::Main)
            }
            Screen::Player(_) | Screen::Setup | Screen::Log | Screen::Import => {
                self.go(Screen::Main)
            }
            Screen::Main if self.tab == Tab::Keywords && self.word_open => {
                self.word_open = false;
                Flow::Redraw(Change::Screen)
            }
            Screen::Main if self.from_card && self.open.is_some() => {
                self.from_card = false;
                self.card_words = None;
                self.tab = Tab::Cards;
                self.screen = Screen::Card;
                self.page = 0;
                self.sink.set(None);
                Flow::Redraw(Change::Screen)
            }
            Screen::Main if self.tab == Tab::Collection && self.filter_open => {
                self.filter_open = false;
                Flow::Redraw(Change::Screen)
            }
            Screen::Main if self.tab == Tab::Cards && self.kb_open => {
                self.kb_open = false;
                Flow::Redraw(Change::Screen)
            }
            Screen::Main if self.tab == Tab::Cards && self.phase != Phase::Idle => {
                self.phase = Phase::Idle;
                self.query.clear();
                self.cursor = 0;
                self.go(Screen::Main)
            }
            Screen::Main => {
                self.save();
                Flow::Exit(0)
            }
        }
    }
}

impl MtgApp {
    /// The table as it is laid out, when it is what the screen shows.
    fn table(&self) -> Option<(usize, bool, bool)> {
        (self.screen == Screen::Main && self.tab == Tab::Life).then_some((
            self.game.players.len(),
            self.game.landscape,
            self.game.facing,
        ))
    }

    fn handle(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Close if self.screen == Screen::Main => {
                self.save();
                Flow::Exit(0)
            }
            Msg::Quit => {
                self.save();
                Flow::Exit(0)
            }
            Msg::Close | Msg::Back => self.back(),
            Msg::Tab(i) => {
                self.tab = [
                    Tab::Life,
                    Tab::Dice,
                    Tab::Cards,
                    Tab::Collection,
                    Tab::Keywords,
                ][i.min(4)];
                self.kb_open = false;
                self.filter_open = false;
                self.word_open = false;
                self.from_card = false;
                self.card_words = None;
                self.go(Screen::Main)
            }
            Msg::Life(i, d) => self.play(|g| g.life(i, d)),
            Msg::Poison(i, d) => self.play(|g| g.poison(i, d)),
            Msg::Casts(i, d) => self.play(|g| g.casts(i, d)),
            Msg::Commander(i, from, d) => self.play(|g| g.commander(i, from, d)),
            Msg::OpenPlayer(i) if i < self.game.players.len() => self.go(Screen::Player(i)),
            Msg::OpenPlayer(_) => Flow::Stay,
            Msg::Undo => match self.undo.pop() {
                Some(g) => {
                    self.game = g;
                    self.dirty = true;
                    self.pending = [None; MAX_PLAYERS];
                    self.last_change = None;
                    if matches!(self.screen, Screen::Player(i) if i >= self.game.players.len()) {
                        self.screen = Screen::Main;
                    }
                    Flow::Redraw(Change::Content)
                }
                None => Flow::Stay,
            },
            Msg::Setup => {
                self.setup_players = self.game.players.len();
                self.setup_start = self.game.start;
                self.go(Screen::Setup)
            }
            Msg::SetPlayers(i) => {
                self.setup_players = i + 2;
                Flow::Redraw(Change::Content)
            }
            Msg::SetStart(i) => {
                self.setup_start = START_LIVES[i.min(START_LIVES.len() - 1)];
                Flow::Redraw(Change::Content)
            }
            Msg::ToggleFacing => self.play(|g| g.facing = !g.facing),
            Msg::ToggleLandscape => self.play(|g| g.landscape = !g.landscape),
            Msg::Log => self.go(Screen::Log),
            Msg::Glossary => {
                self.from_card = self.screen == Screen::Card;
                self.card_words = self.open.as_ref().filter(|_| self.from_card).map(|o| {
                    let text: String = o
                        .card
                        .faces()
                        .iter()
                        .map(|f| f.oracle_text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    (
                        o.card.name().to_string(),
                        crate::glossary::find(&text, &o.card.keywords),
                    )
                });
                self.tab = Tab::Keywords;
                self.word.clear();
                self.word_cursor = 0;
                self.word_open = false;
                self.go(Screen::Main)
            }
            Msg::WordFocus(at) => {
                self.word_cursor = at.min(self.word.chars().count());
                let was = self.word_open;
                self.word_open = true;
                Flow::Redraw(if was { Change::Content } else { Change::Screen })
            }
            Msg::WordClear => {
                self.card_words = None;
                self.word.clear();
                self.word_cursor = 0;
                self.page = 0;
                self.sink.set(None);
                Flow::Redraw(Change::Content)
            }
            Msg::Key(k) if self.tab == Tab::Keywords => {
                let before = self.word.clone();
                match self.kb.apply_at(k, &mut self.word, &mut self.word_cursor) {
                    Some(KeyPress::Enter) | Some(KeyPress::Hide) => {
                        self.word_open = false;
                        Flow::Redraw(Change::Screen)
                    }
                    _ => {
                        if self.word != before {
                            self.card_words = None;
                            self.page = 0;
                            self.sink.set(None);
                        }
                        Flow::Redraw(Change::Content)
                    }
                }
            }
            Msg::DiceCount(d) => {
                let n = (self.dice as i32 + d).clamp(1, dice::MAX_DICE as i32) as u8;
                if n == self.dice {
                    return Flow::Stay;
                }
                self.dice = n;
                Flow::Redraw(Change::Content)
            }
            Msg::NewGame => {
                let (n, start) = (self.setup_players, self.setup_start);
                self.play(|g| {
                    let (facing, landscape) = (g.facing, g.landscape);
                    *g = Game::new(n, start);
                    (g.facing, g.landscape) = (facing, landscape);
                });
                self.pending = [None; MAX_PLAYERS];
                self.last_change = None;
                self.go(Screen::Main)
            }
            Msg::Roll(kind) => {
                if let Some(old) = self.roll.take() {
                    self.history.insert(0, old);
                    self.history.truncate(MAX_HISTORY);
                }
                self.roll = Some(dice::roll(&mut self.rng, kind));
                self.rolls += 1;
                Flow::Redraw(Change::Content)
            }
            Msg::Focus(at) => {
                self.cursor = at.min(self.query.chars().count());
                let was = self.kb_open;
                self.kb_open = true;
                Flow::Redraw(if was { Change::Content } else { Change::Screen })
            }
            Msg::Import => {
                self.exports = collection::find_exports(&self.books);
                self.import_note = None;
                self.go(Screen::Import)
            }
            Msg::ImportFile(i) => self.import(i),
            Msg::FilterFocus(at) => {
                self.filter_cursor = at.min(self.filter.chars().count());
                let was = self.filter_open;
                self.filter_open = true;
                Flow::Redraw(if was { Change::Content } else { Change::Screen })
            }
            Msg::FilterClear => {
                self.filter.clear();
                self.filter_cursor = 0;
                self.refilter();
                Flow::Redraw(Change::Content)
            }
            Msg::OpenOwned(i) => {
                let Some(e) = self.owned.entries.get(i).cloned() else {
                    return Flow::Stay;
                };
                self.owned_note = None;
                self.import_note = None;
                if scryfall::card_url(&e.scryfall_id).is_some() {
                    self.fetching = Some(e.scryfall_id.clone());
                    self.worker.request(Job::Card(e.scryfall_id));
                    Flow::Redraw(Change::Content)
                } else {
                    // No id in the export: look the card up by its name.
                    self.tab = Tab::Cards;
                    self.query = format!("!\"{}\"", e.name);
                    self.cursor = self.query.chars().count();
                    self.run_search()
                }
            }
            Msg::Key(k) if self.tab == Tab::Collection => {
                let before = self.filter.clone();
                match self
                    .kb
                    .apply_at(k, &mut self.filter, &mut self.filter_cursor)
                {
                    Some(KeyPress::Enter) | Some(KeyPress::Hide) => {
                        self.filter_open = false;
                        Flow::Redraw(Change::Screen)
                    }
                    _ => {
                        if self.filter != before {
                            self.refilter();
                        }
                        Flow::Redraw(Change::Content)
                    }
                }
            }
            Msg::Key(k) => match self.kb.apply_at(k, &mut self.query, &mut self.cursor) {
                Some(KeyPress::Enter) => self.run_search(),
                Some(KeyPress::Hide) => {
                    self.kb_open = false;
                    Flow::Redraw(Change::Screen)
                }
                _ => Flow::Redraw(Change::Content),
            },
            Msg::RunSearch | Msg::Retry => self.run_search(),
            Msg::ClearSearch => {
                self.query.clear();
                self.cursor = 0;
                self.phase = Phase::Idle;
                self.kb_open = true;
                self.go(Screen::Main)
            }
            Msg::OpenResult(i) => match self.found.cards.get(i).cloned() {
                Some(c) => self.open_card(c),
                None => Flow::Stay,
            },
            Msg::OpenRecent(i) => match self.recent.get(i).cloned() {
                Some(c) => self.open_card(c),
                None => Flow::Stay,
            },
            Msg::Seg(i) => {
                if let Some(o) = self.open.as_mut() {
                    o.seg = i;
                }
                self.page = 0;
                self.sink.set(None);
                self.load_part();
                Flow::Redraw(Change::Screen)
            }
            Msg::TurnOver => {
                if let Some(o) = self.open.as_mut() {
                    o.side = (o.side + 1) % o.card.images().len().max(1);
                    o.image = Load::Idle;
                }
                self.load_part();
                Flow::Redraw(Change::Content)
            }
            Msg::WifiOn => {
                if let Some(w) = cx.platform_mut().wifi.as_mut() {
                    let _ = w.set_enabled(true);
                }
                Flow::Redraw(Change::Content)
            }
            Msg::PagePrev => self.turn_page(-1),
            Msg::PageNext => self.turn_page(1),
            Msg::Changed => Flow::Redraw(Change::Content),
            Msg::Redraw => Flow::Redraw(Change::Screen),
        }
    }
}

impl RosieApp for MtgApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        let before = self.table();
        let flow = self.handle(msg, cx);
        let after = self.table();
        // The table comes (back) on screen, or its seats moved: on the panel a partial
        // update there has left pieces of the picture before it. Start from a clean one.
        if after.is_some() && after != before {
            cx.request_full_refresh();
            if matches!(flow, Flow::Redraw(_)) {
                return Flow::Redraw(Change::Screen);
            }
        }
        flow
    }

    /// A USB keyboard types the card name while the field is open.
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if !key.down {
            return None;
        }
        if self.typing() {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
        }
        rosie_app::rosie_platform::nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
    }

    fn devices_changed(&mut self, _keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Redraw)
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            Key::Back => Some(Msg::Back),
            Key::Home => Some(Msg::Quit),
            Key::PageForward if self.paged() => Some(Msg::PageNext),
            Key::PageBack if self.paged() => Some(Msg::PagePrev),
            _ => None,
        }
    }

    fn swipe(&mut self, dir: Dir, _cx: &mut Ctx) -> Option<Msg> {
        match dir {
            Dir::Left if self.paged() => Some(Msg::PageNext),
            Dir::Right if self.paged() => Some(Msg::PagePrev),
            _ => None,
        }
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        self.save();
        let wait = self.sim.then_some(Duration::from_secs(30));
        let done = self.worker.poll(wait);
        let mut any = !done.is_empty();
        done.into_iter().for_each(|d| self.take(d));
        for p in self.pending.iter_mut() {
            if p.is_some_and(|(_, t)| t.elapsed() >= DELTA) {
                *p = None;
                any = true;
            }
        }
        any.then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Never None: the SDK only keeps ticking an app that ticked from the start.
        Some(Duration::from_millis(
            if self.worker.busy() || self.pending.iter().any(Option::is_some) {
                FAST_MS
            } else {
                IDLE_MS
            },
        ))
    }
}
