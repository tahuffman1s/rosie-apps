//! Playing: the game with its saves and its rewind, and how its picture goes to the panel.
//!
//! The picture is shown with the panel in its mode for games (`rosie_app::game`), in the
//! quick two-tone mode: a small change goes to the panel at once, tile by tile, and a new
//! screen (a battle beginning) goes out whole, as one picture ([`Sender`]). It stays in black and white dots even when it stands
//! still: it is never cleaned up into greys, which would hold the next change back while
//! the panel leaves them. The console's own screens (the shelf, the menus) are pictures of
//! the same size and go the same way.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender as Channel};
use std::sync::{Arc, Mutex, MutexGuard};

use rosie_app::game::GameScreen;
use rosie_app::rosie_platform::{Refresh, Waveform};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;

use crate::cheats;
use crate::cheevo;
use crate::core::{H, W};
use crate::machine::button;
use crate::machine::{self, Machine};
use crate::pad;
use crate::shelf::{read_shot, Game, Meta, Saves, Settings, Writer};
use tusche::present::{BySpeed, Options, Presenter};
use tusche::Leave;

/// One picture of the game, in microseconds (59.73 a second).
pub const FRAME_US: u64 = 16_743;
/// A touch shorter than this many pictures still counts as a press this long.
pub const HOLD_FRAMES: u8 = 3;
/// How often the game's picture is looked at and sent to the panel (ms): about as often
/// as the panel's quick mode can start a new picture of a part of the screen, and seldom
/// enough that its updates in flight never run out.
pub const SHOW_EVERY_MS: u64 = 40;
/// And of a game the reader only just keeps up with: ten times a second, a little more
/// than the panel shows a tile that keeps changing.
pub const SHOW_PRESSED_MS: u64 = 100;
/// The rewind keeps a moment every this many pictures of the game (half a second), and
/// this many of them (two minutes).
pub const REWIND_FRAMES: u32 = 30;
pub const REWIND_KEEP: usize = 240;

/// How many moments the rewind keeps (the options' REWIND): up to [`REWIND_KEEP`]; with
/// none, no moment is kept as the game runs.
static REWIND_MOST: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(REWIND_KEEP);

/// The rewind going back so many seconds (0: none).
/// The options' MOTION and RUN AHEAD, for the second core and the sender.
static QUICK_LOOKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RUN_AHEAD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static BY_SPEED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SIXTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DIRECT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The options' DIRECT DRIVE: what moves goes in the display's direct mode where it has
/// one (else, and with this off, in its fast mode).
pub fn set_direct(on: bool) {
    DIRECT.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn direct() -> bool {
    DIRECT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The picture looked at 60 times a second and sent at once, or (`by_speed`) at once
/// where the dots a tile turns have arrived and held where they are on their way (else
/// 25 times, a tile again when the panel has shown it); and shown `ahead` pictures ahead
/// of the game. `sixty`: with quick, every picture of the game where it has the time.
pub fn set_motion(quick: bool, sixty: bool, by_speed: bool, ahead: u8) {
    QUICK_LOOKS.store(quick || by_speed, std::sync::atomic::Ordering::Relaxed);
    SIXTY.store(
        quick && sixty && !by_speed,
        std::sync::atomic::Ordering::Relaxed,
    );
    BY_SPEED.store(by_speed, std::sync::atomic::Ordering::Relaxed);
    RUN_AHEAD.store(ahead.min(3), std::sync::atomic::Ordering::Relaxed);
}

fn by_speed() -> bool {
    BY_SPEED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The first of [`LOOKS_MS`] the options' MOTION lets the picture be looked at by: every
/// picture of the game only where that was asked for.
fn looks_top() -> usize {
    !SIXTY.load(std::sync::atomic::Ordering::Relaxed) as usize
}

fn quick_looks() -> bool {
    QUICK_LOOKS.load(std::sync::atomic::Ordering::Relaxed)
}

/// How often the game's picture is looked at (ms).
fn show_every() -> u64 {
    if quick_looks() {
        LOOKS_MS[looks_top()]
    } else {
        SHOW_EVERY_MS
    }
}

/// With QUICK, how often the picture is looked at (ms), from every picture of the game's
/// down: see [`Looks`]. Every one only where the options ask for it (QUICK 60): drawn, a picture of an Advance game takes
/// the reader about three times what it takes run undrawn (8 ms more, measured), which
/// with all else leaves the game no time, and the panel, whose dots take a fifth of a
/// second to turn, shows little more for it.
const LOOKS_MS: [u64; 5] = [16, 33, 50, 67, 100];

/// With QUICK the game's speed comes first: a picture drawn and sent costs the reader
/// time the game may not have. Second by second: a game that ran slow is looked at less
/// often (the next of [`LOOKS_MS`]); one that ran at its speed with time to spare for a
/// few seconds is tried more often again, and when that made it slow, the next try waits
/// twice as long (up to a minute), so it does not falter again and again. `top` is the
/// first of [`LOOKS_MS`] it may go to; every picture of the game is tried only with more
/// time to spare, as it costs the most.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    /// Which of [`LOOKS_MS`].
    step: usize,
    /// Seconds at full speed with time to spare, and how many a try waits for.
    good: u32,
    wait: u32,
    /// The last change was a try at more looks.
    tried: bool,
}

impl Default for Looks {
    fn default() -> Self {
        Looks {
            step: 0,
            good: 0,
            wait: 3,
            tried: false,
        }
    }
}

impl Looks {
    pub fn every_ms(&self, top: usize) -> u64 {
        LOOKS_MS[self.step.max(top)]
    }

    /// A second went by: the game ran at `speed` percent of its own, a picture of it
    /// taking the second core `each_us`.
    pub fn second(&mut self, speed: u32, each_us: u64, top: usize) {
        self.step = self.step.max(top);
        let spare = if self.step == 1 { 8_000 } else { 11_000 };
        if speed < 97 {
            if self.tried {
                self.wait = (self.wait * 2).min(60);
            }
            self.step = (self.step + 1).min(LOOKS_MS.len() - 1);
            (self.good, self.tried) = (0, false);
        } else if each_us < spare {
            if std::mem::take(&mut self.tried) {
                // The try held.
                self.wait = 3;
            }
            self.good += 1;
            if self.good >= self.wait && self.step > top {
                self.step -= 1;
                (self.good, self.tried) = (0, true);
            }
        } else {
            (self.good, self.tried) = (0, false);
        }
    }
}

pub fn set_rewind(seconds: u32) {
    let moments = seconds as u64 * 1_000_000 / (FRAME_US * REWIND_FRAMES as u64);
    REWIND_MOST.store(
        (moments as usize).min(REWIND_KEEP),
        std::sync::atomic::Ordering::Relaxed,
    );
}

fn rewind_most() -> usize {
    REWIND_MOST.load(std::sync::atomic::Ordering::Relaxed)
}
/// The most memory the rewind takes (bytes): a game with a big memory keeps fewer moments.
const REWIND_BYTES: usize = 32 << 20;

/// A moment of the game the rewind can go back to, and its picture.
pub struct Moment {
    pub state: Vec<u8>,
    pub grey: Vec<u8>,
}

/// The console, and the pictures since the rewind last kept a moment.
pub struct Engine {
    pub m: Box<dyn Machine>,
    since: u32,
    /// The cheats switched on.
    cheats: cheats::Active,
    /// The achievements not yet earned, by id.
    cheevos: Vec<(u32, cheevo::Trigger)>,
    /// Achievements that came true, not yet taken.
    fired: Vec<u32>,
}

impl Engine {
    fn new(m: Box<dyn Machine>) -> Engine {
        Engine {
            m,
            since: 0,
            cheats: cheats::Active::default(),
            cheevos: Vec::new(),
            fired: Vec::new(),
        }
    }

    /// A picture of the game, and the cheats after it; then the achievements are tested
    /// (not while a cheat is on).
    fn frame(&mut self, held: u16, draw: bool) {
        self.m.run_frame(draw);
        if !self.cheats.is_empty() {
            self.cheats.apply(&mut *self.m, held);
            return;
        }
        if !self.cheevos.is_empty() {
            let Engine {
                m, cheevos, fired, ..
            } = self;
            let m: &dyn Machine = &**m;
            let peek = |a: u32| m.ra_peek(a);
            for (id, t) in cheevos.iter_mut() {
                if t.test(&peek) {
                    fired.push(*id);
                }
            }
        }
    }
}

impl std::ops::Deref for Engine {
    type Target = dyn Machine;
    fn deref(&self) -> &(dyn Machine + 'static) {
        &*self.m
    }
}

impl std::ops::DerefMut for Engine {
    fn deref_mut(&mut self) -> &mut (dyn Machine + 'static) {
        &mut *self.m
    }
}

/// Pictures of the game for the second core to run: the buttons for each, whether to draw
/// the last, and the time if it changed.
struct Batch {
    buttons: Vec<u16>,
    draw: bool,
    clock: Option<i64>,
}

/// What the second core gives back: the moments it kept for the rewind, and the last
/// picture if it drew it.
struct Done {
    moments: Vec<Moment>,
    grey: Option<Vec<u8>>,
    /// How long the batch took the second core (us), and what the core counted in it.
    took_us: u64,
    tally: Option<inkboy_gba::Tally>,
    /// Of `took_us`, keeping moments for the rewind and making the greys.
    kept_us: u64,
}

/// What the second core did since the speed was last worked out: its time (us), and what
/// the core counted (see `Machine::take_tally`).
#[derive(Default)]
pub struct Load {
    pub us: u64,
    pub tally: [u64; 10],
    pub recompiles: Option<bool>,
    pub dirtied: u64,
    pub spent_ns: [u64; 8],
    pub kept_us: u64,
    pub code_kb: u32,
}

/// The second core: runs batches of pictures while the first draws the last ones on the
/// panel (the reader's processor has two).
struct Worker {
    tx: Channel<Batch>,
    rx: Receiver<Done>,
    in_flight: usize,
}

impl Worker {
    fn start(engine: Arc<Mutex<Engine>>) -> Worker {
        let (tx, jobs) = mpsc::channel::<Batch>();
        let (done, rx) = mpsc::channel::<Done>();
        std::thread::Builder::new()
            .name("inkboy-game".into())
            .spawn(move || {
                for b in jobs {
                    let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some(t) = b.clock {
                        e.set_clock(t);
                    }
                    let began = std::time::Instant::now();
                    let mut kept_us = 0;
                    let mut moments = Vec::new();
                    let last = b.buttons.len().saturating_sub(1);
                    for (i, held) in b.buttons.iter().enumerate() {
                        e.set_buttons(*held);
                        e.since += 1;
                        let moment = e.since >= REWIND_FRAMES && rewind_most() > 0;
                        e.frame(*held, (b.draw && i == last) || moment);
                        if moment {
                            e.since = 0;
                            let t = std::time::Instant::now();
                            moments.push(Moment {
                                state: e.save_state(),
                                grey: grey_of(&**e),
                            });
                            kept_us += t.elapsed().as_micros() as u64;
                        }
                    }
                    let t = std::time::Instant::now();
                    // Run ahead: the picture shown is the one the game will have a few
                    // pictures on with the buttons as they are, so that it is on the
                    // panel when the game gets there. The game itself is put back.
                    let ahead = RUN_AHEAD.load(std::sync::atomic::Ordering::Relaxed);
                    let grey = if b.draw && ahead > 0 {
                        let now = e.save_state();
                        for k in 0..ahead {
                            e.m.run_frame(k + 1 == ahead);
                        }
                        let grey = grey_of(&**e);
                        let _ = e.load_state(&now);
                        Some(grey)
                    } else {
                        b.draw.then(|| grey_of(&**e))
                    };
                    kept_us += t.elapsed().as_micros() as u64;
                    let tally = e.m.take_tally();
                    drop(e);
                    let took_us = began.elapsed().as_micros() as u64;
                    if done
                        .send(Done {
                            moments,
                            grey,
                            took_us,
                            tally,
                            kept_us,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("a thread for the game");
        Worker {
            tx,
            rx,
            in_flight: 0,
        }
    }
}

/// The picture now, as greys.
fn grey_of(m: &dyn Machine) -> Vec<u8> {
    let (w, h) = m.size();
    let mut out = vec![0; w * h];
    m.grey(&mut out);
    out
}

pub struct Session {
    pub game: Game,
    /// The console, whichever it is: run on the second core between pictures shown.
    engine: Arc<Mutex<Engine>>,
    worker: Option<Worker>,
    /// The last picture the second core drew, not shown yet.
    drawn: Option<Vec<u8>>,
    pub saves: Saves,
    pub meta: Meta,
    /// Fast forward is on.
    pub fast: bool,
    /// Why the game stopped by itself, to say on the pause screen.
    pub note: Option<String>,
    played_us: u64,
    /// The files are written by this, off the game's way.
    writer: Writer,
    /// The moments of the last minutes, oldest first.
    pub rewind: VecDeque<Moment>,
    /// The game's cheats, when known.
    pub cheats: Option<cheats::Found>,
    /// The names of those switched on.
    pub cheats_on: BTreeSet<String>,
    /// The conditions of the achievements being looked for, by id.
    cheevo_src: Vec<(u32, String)>,
    /// The box popped up over the game, and when it came (ms).
    pub popup: Option<(crate::popup::Popup, u64)>,
    /// When a screenshot was taken (ms): the picture flashes, and says so.
    pub flash: Option<u64>,
    /// Where what the recompiler's self-check finds is written down.
    log: PathBuf,
    /// The second core's work since the speed was last worked out.
    pub load: Load,
}

fn boot(game: &Game, saves: &Saves) -> Result<Box<dyn Machine>, String> {
    let rom = match &game.path {
        None => crate::practice::rom(),
        Some(p) => std::fs::read(p)
            .map_err(|_| "The game file could not be read. Was it moved or deleted?".to_string())?,
    };
    // The game's own save: ours, or one copied to the reader next to the game.
    let beside = game.path.as_ref().map(|p| p.with_extension("sav"));
    let sav = std::fs::read(saves.battery())
        .ok()
        .or_else(|| beside.and_then(|p| std::fs::read(p).ok()));
    let hint = game
        .path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    machine::open(&hint, rom, sav.as_deref())
}

impl Session {
    /// Start the game, at the moment it was left if it was played before.
    pub fn open(game: &Game, data: &Path, now: i64) -> Result<Session, String> {
        let saves = Saves::new(data, &game.key);
        let mut gb = boot(game, &saves)?;
        gb.set_clock(now);
        if let Ok(state) = std::fs::read(saves.auto()) {
            // A state that does not load (another version of the app) is passed over: the
            // game starts from its own save instead.
            let _ = gb.load_state(&state);
        } else {
            // So there is a picture to show before the first button.
            gb.run_frame(true);
        }
        let meta = saves.meta();
        let cheats_on: BTreeSet<String> = std::fs::read(saves.cheats_on())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut s = Session {
            game: game.clone(),
            engine: Arc::new(Mutex::new(Engine::new(gb))),
            worker: None,
            drawn: None,
            saves,
            meta,
            fast: false,
            note: None,
            played_us: 0,
            writer: Writer::default(),
            rewind: VecDeque::new(),
            cheats: None,
            cheats_on,
            cheevo_src: Vec::new(),
            popup: None,
            flash: None,
            log: data.join("recompiler.log"),
            load: Load::default(),
        };
        // Cheats kept from before are on again at once.
        if let Some(list) = cheats::kept(data, game) {
            s.set_cheats(cheats::Found::List(list));
        }
        Ok(s)
    }

    /// Run one picture of the game, drawn when `draw` (or when a moment is kept of it).
    pub fn step(&mut self, buttons: u16, draw: bool) {
        self.settle();
        let moment = {
            let mut e = self.gb();
            e.set_buttons(buttons);
            e.since += 1;
            let moment = e.since >= REWIND_FRAMES && rewind_most() > 0;
            e.frame(buttons, draw || moment);
            moment
        };
        if moment {
            self.remember();
        }
    }

    /// Stop: the pictures on the second core are waited for, and their last one is not
    /// shown (the game is paused, or left).
    pub fn hold(&mut self) {
        self.settle();
        self.drawn = None;
    }

    /// The console (waiting for the second core if it is running pictures).
    pub fn gb(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Hand pictures to the second core: the buttons for each, whether to draw the last,
    /// and the time if it changed. They run while the panel is drawn.
    fn lend(&mut self, buttons: Vec<u16>, draw: bool, clock: Option<i64>) {
        let w = self
            .worker
            .get_or_insert_with(|| Worker::start(self.engine.clone()));
        if w.tx
            .send(Batch {
                buttons,
                draw,
                clock,
            })
            .is_ok()
        {
            w.in_flight += 1;
        }
    }

    /// Wait for the pictures handed to the second core: their moments go to the rewind,
    /// their last picture to [`drawn`](Self::drawn).
    pub fn settle(&mut self) {
        while let Some(w) = self.worker.as_mut().filter(|w| w.in_flight > 0) {
            let Ok(done) = w.rx.recv() else {
                w.in_flight = 0;
                break;
            };
            w.in_flight -= 1;
            self.load.us += done.took_us;
            self.load.kept_us += done.kept_us;
            if let Some(t) = done.tally {
                for (sum, n) in self.load.tally.iter_mut().zip(t.counts) {
                    *sum += n as u64;
                }
                for (sum, n) in self.load.spent_ns.iter_mut().zip(t.spent_ns) {
                    *sum += n;
                }
                self.load.dirtied += t.dirtied as u64;
                self.load.code_kb = t.code_kb;
                self.load.recompiles = Some(t.recompiles);
            }
            for m in done.moments {
                self.keep_moment(m);
            }
            if done.grey.is_some() {
                self.drawn = done.grey;
            }
        }
    }

    /// Keep this moment for the rewind.
    pub fn remember(&mut self) {
        self.settle();
        let state = {
            let mut e = self.gb();
            e.since = 0;
            e.save_state()
        };
        let grey = self.shot();
        self.keep_moment(Moment { state, grey });
    }

    fn keep_moment(&mut self, m: Moment) {
        let Moment { state, grey } = m;
        let each = state.len() + grey.len();
        let most = (REWIND_BYTES / each.max(1)).clamp(2, rewind_most().max(2));
        while self.rewind.len() > most {
            self.rewind.pop_front();
        }
        if self.rewind.len() >= most {
            // The oldest goes, and its room serves again.
            if let Some(mut old) = self.rewind.pop_front() {
                old.state.clear();
                old.state.extend_from_slice(&state);
                old.grey.copy_from_slice(&grey);
                self.rewind.push_back(old);
                return;
            }
        }
        self.rewind.push_back(Moment { state, grey });
    }

    /// Go back to moment `i` of the rewind and play on from there: the later ones go.
    pub fn rewind_to(&mut self, i: usize) -> Result<(), String> {
        self.settle();
        self.drawn = None;
        let m = self.rewind.get(i).ok_or("No such moment.")?;
        let mut e = self.engine.lock().unwrap_or_else(|p| p.into_inner());
        e.load_state(&m.state)?;
        e.since = 0;
        drop(e);
        self.rewind.truncate(i + 1);
        self.restart_cheevos();
        Ok(())
    }

    /// The picture now, as greys.
    pub fn shot(&self) -> Vec<u8> {
        grey_of(&**self.gb())
    }

    /// The game's own save, when it changed: written soon, without waiting for it.
    pub fn keep_battery(&mut self) {
        let sav = self.gb().changed_save();
        if let Some(sav) = sav {
            self.writer.write(self.saves.battery(), sav);
        }
    }

    fn put_meta(&self) {
        let bytes = serde_json::to_vec(&self.meta).unwrap_or_default();
        self.writer.write(self.saves.meta_file(), bytes);
    }

    /// What the recompiler's self-check found, added to its log (kept under a megabyte).
    fn write_log(&mut self) {
        let found = self.gb().take_log();
        if found.is_empty() {
            return;
        }
        let mut text = std::fs::read_to_string(&self.log).unwrap_or_default();
        if text.len() > 1 << 20 {
            text.clear();
        }
        for line in found {
            text.push_str(&format!("{}: {line}\n", self.game.name));
        }
        crate::shelf::write_atomic(&self.log, text.as_bytes());
    }

    /// How long the game has been played in all, up to now (s).
    pub fn played_seconds(&self) -> u64 {
        self.meta.seconds + self.played_us / 1_000_000
    }

    /// Everything, to be written soon: the game goes on meanwhile.
    pub fn keep_soon(&mut self, now: i64) {
        self.write_log();
        self.keep_battery();
        let state = self.gb().save_state();
        self.writer.write(self.saves.auto(), state);
        self.writer.write(self.saves.auto_shot(), self.shot());
        self.meta.last_played = now;
        self.meta.seconds += self.played_us / 1_000_000;
        self.played_us %= 1_000_000;
        self.put_meta();
    }

    /// Write everything down: the game can be closed, or the reader switched off.
    pub fn keep(&mut self, now: i64) {
        self.keep_soon(now);
        self.writer.flush();
    }

    pub fn save_slot(&mut self, n: usize, now: i64) {
        let state = self.gb().save_state();
        self.writer.write(self.saves.slot(n), state);
        self.writer.write(self.saves.slot_shot(n), self.shot());
        self.meta.slots[n] = Some(now);
        self.put_meta();
        self.writer.flush();
    }

    /// A slot locked, or free again: nothing is saved over a locked one.
    pub fn toggle_lock(&mut self, n: usize) {
        if let Some(l) = self.meta.locked.get_mut(n) {
            *l = !*l;
            self.put_meta();
            self.writer.flush();
        }
    }

    pub fn load_slot(&mut self, n: usize) -> Result<(), String> {
        self.writer.flush();
        let state = std::fs::read(self.saves.slot(n)).map_err(|_| "EMPTY".to_string())?;
        self.settle();
        self.drawn = None;
        let mut e = self.gb();
        e.load_state(&state)?;
        e.since = 0;
        drop(e);
        self.rewind.clear();
        self.restart_cheevos();
        Ok(())
    }

    /// Time played, counted until it is next kept.
    pub fn played(&mut self, us: u64) {
        self.played_us += us;
    }

    pub fn slot_shot(&self, n: usize) -> Option<Vec<u8>> {
        read_shot(&self.saves.slot_shot(n))
    }

    /// Switch the game off and on again. Its own save stays; the moment it was at is gone.
    pub fn restart(&mut self, now: i64) -> Result<(), String> {
        self.keep_battery();
        self.writer.flush();
        let mut gb = boot(&self.game, &self.saves)?;
        gb.set_clock(now);
        gb.run_frame(true);
        self.settle();
        self.drawn = None;
        *self.gb() = Engine::new(gb);
        self.rewind.clear();
        self.switch_cheats();
        Ok(())
    }

    /// The game's cheats are known: kept, and those switched on before are on again.
    pub fn set_cheats(&mut self, found: cheats::Found) {
        self.cheats = Some(found);
        self.switch_cheats();
    }

    /// The cheats switched on, as the game has them.
    pub fn cheats_on(&self) -> usize {
        match &self.cheats {
            Some(cheats::Found::List(l)) => l
                .iter()
                .filter(|c| self.cheats_on.contains(&c.name))
                .count(),
            _ => 0,
        }
    }

    /// A cheat of the list on or off (and written down).
    pub fn toggle_cheat(&mut self, i: usize) {
        let Some(cheats::Found::List(l)) = &self.cheats else {
            return;
        };
        let Some(c) = l.get(i) else { return };
        if !self.cheats_on.remove(&c.name) {
            self.cheats_on.insert(c.name.clone());
        }
        let names: Vec<&String> = self.cheats_on.iter().collect();
        crate::shelf::write_atomic(
            &self.saves.cheats_on(),
            &serde_json::to_vec(&names).unwrap_or_default(),
        );
        self.switch_cheats();
    }

    /// Look for these achievements (id and condition); those whose condition cannot be read
    /// are left out. How many are looked for.
    pub fn set_cheevos(&mut self, list: Vec<(u32, String)>) -> usize {
        self.cheevo_src = list;
        self.restart_cheevos()
    }

    /// The achievements looked for from the start again: after the game jumped (a file
    /// loaded, the rewind), each waits for its condition not to hold before it can come true.
    fn restart_cheevos(&mut self) -> usize {
        self.settle();
        let list: Vec<(u32, cheevo::Trigger)> = self
            .cheevo_src
            .iter()
            .filter_map(|(id, m)| Some((*id, cheevo::Trigger::parse(m)?)))
            .collect();
        let n = list.len();
        let mut e = self.engine.lock().unwrap_or_else(|p| p.into_inner());
        e.cheevos = list;
        e.fired.clear();
        n
    }

    /// The picture now, in colour and three times as large, as a PNG in `books`/Screenshots
    /// ("<game> 001.png", the next number free).
    pub fn screenshot(&self, books: &Path) -> Result<PathBuf, String> {
        let (rgb, (w, h)) = {
            let e = self.gb();
            (e.rgb(), e.size())
        };
        const BIG: usize = 3;
        let mut big = vec![0u8; w * BIG * h * BIG * 3];
        for y in 0..h * BIG {
            for x in 0..w * BIG {
                let from = ((y / BIG) * w + x / BIG) * 3;
                let to = (y * w * BIG + x) * 3;
                big[to..to + 3].copy_from_slice(&rgb[from..from + 3]);
            }
        }
        let dir = books.join("Screenshots");
        std::fs::create_dir_all(&dir)
            .map_err(|_| "THE SCREENSHOT COULD NOT BE SAVED".to_string())?;
        let name: String = self
            .game
            .name
            .chars()
            .map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c })
            .collect();
        let path = (1..10_000)
            .map(|n| dir.join(format!("{name} {n:03}.png")))
            .find(|p| !p.exists())
            .ok_or("TOO MANY SCREENSHOTS")?;
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, (w * BIG) as u32, (h * BIG) as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().map_err(|e| e.to_string())?;
            wr.write_image_data(&big).map_err(|e| e.to_string())?;
        }
        crate::shelf::write_atomic(&path, &out);
        Ok(path)
    }

    /// Achievements that came true since last asked.
    pub fn take_earned(&mut self) -> Vec<u32> {
        let mut e = self.engine.lock().unwrap_or_else(|p| p.into_inner());
        let fired = std::mem::take(&mut e.fired);
        e.cheevos.retain(|(id, _)| !fired.contains(id));
        fired
    }

    fn switch_cheats(&mut self) {
        self.settle();
        let on: Vec<cheats::Cheat> = match &self.cheats {
            Some(cheats::Found::List(l)) => l
                .iter()
                .filter(|c| self.cheats_on.contains(&c.name))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let mut e = self.engine.lock().unwrap_or_else(|p| p.into_inner());
        let Engine { m, cheats, .. } = &mut *e;
        cheats.switch(&mut **m, &on.iter().collect::<Vec<_>>());
        drop(e);
        self.restart_cheevos();
    }
}

/// The buttons the game sees: what is held, plus what was only just tapped. Opposite
/// directions never go down together (a real pad cannot, and games misbehave).
pub fn pressed(held: u16, latch: &[u8; button::COUNT]) -> u16 {
    let tapped = (0..button::COUNT)
        .filter(|i| latch[*i] > 0)
        .fold(0u16, |b, i| b | 1 << i);
    let dirs = if held & 0x0F != 0 {
        held & 0x0F
    } else {
        tapped & 0x0F
    };
    let mut out = (held | tapped) & !0x0F | dirs;
    if out & (button::LEFT | button::RIGHT) == button::LEFT | button::RIGHT {
        out &= !(button::LEFT | button::RIGHT);
    }
    if out & (button::UP | button::DOWN) == button::UP | button::DOWN {
        out &= !(button::UP | button::DOWN);
    }
    out
}

/// A key of a USB keyboard as game buttons: arrows, Z and X (B and A), Enter (Start),
/// Backspace or right Shift (Select), A and S (L and R).
pub fn typed_button(code: u16) -> u16 {
    match code {
        106 => button::RIGHT,
        105 => button::LEFT,
        103 => button::UP,
        108 => button::DOWN,
        45 => button::A,
        44 => button::B,
        28 | 96 => button::START,
        14 | 54 => button::SELECT,
        30 => button::L,
        31 => button::R,
        _ => 0,
    }
}

/// A tile of the picture, in game dots: the game's own tile size, 40 dots of the panel.
pub const TILE: usize = 8;

/// The screen while the console is on: its front, and the picture on its screen.
pub struct Show {
    /// Since the speed was last told: looks at the picture, times something went to the
    /// panel, times the panel took no more.
    pub tally: [u32; 3],
    /// And the time putting pictures on the screen as dots and handing them to the
    /// panel took (us).
    pub tally_us: u64,
    /// The last look found most of the picture changed: the next flush paints it in one
    /// piece, not tile by tile (a row of dots is set up once, not once a tile: a
    /// picture that scrolls takes 0.34 ms so, 0.57 by tiles, on the machine this was
    /// written on).
    whole: bool,
    pub canvas: Canvas,
    /// The picture as last looked at, as greys.
    grey: Vec<u8>,
    /// The new picture, before it is compared with `grey` (kept to spare an allocation a
    /// picture).
    next: Vec<u8>,
    /// The panel in its mode for games (`rosie_app::game`): a pixel on its way is turned
    /// around rather than waited for.
    pub screen: GameScreen,
    /// Which tiles of the picture go out when: see [`Sender`].
    send: Sender,
    /// When the game's picture is next looked at (ms).
    pub due_ms: u64,
    /// A button went down: the next picture is looked at at once, whenever it is due.
    pub poke: bool,
    /// The buttons drawn pressed.
    pub down: u16,
    /// The panel's quickest mode, for the buttons going down and up (they are black and
    /// white only).
    pub quick: Waveform,
    /// The console's own screen as last looked at (panel dots, black and white), and
    /// whether it is what is shown rather than the game's picture.
    hi: Vec<u8>,
    on_hi: bool,
    /// Where the game's picture is ([`pad::game_area`]): the rest of [`pad::PICTURE`] is
    /// the console's front then, drawn with it.
    pub game_area: Rect,
    /// The game's area when the screen was last painted whole.
    painted_area: Rect,
}

/// The mode the buttons go down and up in: the quickest that only drives the dots that
/// change (the black and white of a button), leaving the grey of the body around them.
pub const KEYS: Waveform = Waveform::A2;

/// What is on the console's screen.
pub enum Pic<'a> {
    /// The game's picture, as greys.
    Game(&'a [u8]),
    /// The console's own screen, in panel dots.
    Screen(&'a [u8]),
}

/// A tile of the console's own screen, in panel dots.
const HI_TILE: usize = TILE * pad::SCALE as usize;
const HI_W: usize = W * pad::SCALE as usize;
const HI_H: usize = H * pad::SCALE as usize;

impl Show {
    pub fn new(canvas: Canvas, screen: GameScreen, quick: Waveform) -> Show {
        Show {
            tally: [0; 3],
            tally_us: 0,
            whole: false,
            canvas,
            grey: vec![255; W * H],
            next: vec![255; W * H],
            screen,
            send: sender(),
            due_ms: 0,
            poke: false,
            down: 0,
            quick,
            hi: vec![255; HI_W * HI_H],
            on_hi: false,
            game_area: pad::PICTURE,
            painted_area: pad::PICTURE,
        }
    }

    /// The mode the picture goes out in while it moves: the quick one, or that of four
    /// greys when the picture is painted in them.
    fn quick(&self) -> Waveform {
        if pad::four() {
            Waveform::Du4
        } else {
            self.quick
        }
    }

    pub fn present(&self, cx: &mut Ctx, rect: Rect, waveform: Waveform, full: bool) {
        let _ = cx.platform_mut().display.present(
            &self.canvas.frame(),
            &[Refresh {
                rect,
                waveform,
                full,
            }],
        );
    }

    /// The buttons in `down` drawn pressed, the others up; only what changed is sent.
    pub fn buttons(
        &mut self,
        cx: &mut Ctx,
        down: u16,
        fast: bool,
        turbo: [bool; 2],
        look: pad::Look,
    ) {
        if down == self.down {
            return;
        }
        let areas = pad::pressed_areas(self.down, down, look);
        pad::draw_controls(&mut self.canvas, down, fast, turbo, look);
        self.down = down;
        let list: Vec<Refresh> = areas
            .into_iter()
            .map(|rect| Refresh {
                rect,
                waveform: KEYS,
                full: false,
            })
            .collect();
        let _ = cx
            .platform_mut()
            .display
            .present(&self.canvas.frame(), &list);
    }

    /// The console's screen as it is, painted into the canvas whole.
    pub fn paint_all(&mut self) {
        let w = self.canvas.width as usize;
        if self.on_hi {
            paint_hi(&mut self.canvas.pixels, w, &self.hi, self.game_area);
        } else {
            pad::paint(&mut self.canvas.pixels, w, &self.grey, self.game_area);
        }
    }

    /// Where the console's screen is: the game's picture, or the console's own screen in
    /// its place.
    fn shown_area(&self) -> Rect {
        self.game_area
    }

    fn take(&mut self, pic: Pic) {
        match pic {
            Pic::Game(grey) => {
                self.grey.clear();
                self.grey.extend_from_slice(grey);
                self.next.clone_from(&self.grey);
                self.on_hi = false;
            }
            Pic::Screen(px) => {
                self.hi.copy_from_slice(px);
                self.on_hi = true;
            }
        }
    }

    /// Paint the whole screen afresh: the front drawn by `front`, and `pic`. `full`: with
    /// a flash, else only what changed.
    pub fn everything(
        &mut self,
        cx: &mut Ctx,
        pic: Pic,
        front: impl FnOnce(&mut Canvas),
        full: bool,
    ) {
        front(&mut self.canvas);
        self.down = 0;
        self.take(pic);
        self.paint_all();
        let all = Rect::new(0, 0, self.canvas.width, self.canvas.height);
        // From one console's screen to another's of another size: the greys of the old
        // front may be where the new screen is, and the quick mode does not clear greys.
        let resized = std::mem::replace(&mut self.painted_area, self.game_area) != self.game_area;
        if resized && !full {
            self.present(cx, all, Waveform::Gc16, false);
        } else if full {
            self.present(cx, all, Waveform::Gc16, true);
        } else {
            // Around the picture in greys, the picture (black and white) in the quick mode.
            let p = self.shown_area();
            let (w, h) = (all.w as i32, all.h as i32);
            let around = [
                Rect::new(0, 0, w as u32, p.y as u32),
                Rect::new(0, p.y, p.x as u32, p.h),
                Rect::new(p.right(), p.y, (w - p.right()) as u32, p.h),
                Rect::new(0, p.bottom(), w as u32, (h - p.bottom()) as u32),
            ];
            let mut list: Vec<Refresh> = around
                .into_iter()
                .map(|rect| Refresh {
                    rect,
                    waveform: Waveform::Gc16,
                    full: false,
                })
                .collect();
            list.push(Refresh {
                rect: p,
                waveform: self.quick(),
                full: false,
            });
            let _ = cx
                .platform_mut()
                .display
                .present(&self.canvas.frame(), &list);
        }
        self.send.redrawn(&tusche::Frame {
            pixels: &self.canvas.pixels,
            width: self.canvas.width as usize,
            height: self.canvas.height as usize,
        });
    }

    /// The console's screen goes from the game's picture to its own or back: all of it at
    /// once, in the quick mode.
    fn switch(&mut self, cx: &mut Ctx, pic: Pic) {
        self.take(pic);
        self.paint_all();
        self.present(cx, self.game_area, self.quick(), false);
        self.send.redrawn(&tusche::Frame {
            pixels: &self.canvas.pixels,
            width: self.canvas.width as usize,
            height: self.canvas.height as usize,
        });
    }

    /// The console's own screen, `px` (panel dots), a step of an animation: all of what
    /// changed goes to the panel now, as one picture in the quick mode.
    pub fn step_screen(&mut self, cx: &mut Ctx, px: &[u8]) {
        if !self.on_hi {
            self.switch(cx, Pic::Screen(px));
            return;
        }
        let mut changed: Option<Rect> = None;
        for ty in 0..ROWS {
            for tx in 0..COLS {
                let differs = (0..HI_TILE).any(|y| {
                    let o = (ty * HI_TILE + y) * HI_W + tx * HI_TILE;
                    self.hi[o..o + HI_TILE] != px[o..o + HI_TILE]
                });
                if differs {
                    let t = HI_TILE as i32;
                    let r = Rect::new(
                        pad::PICTURE.x + tx as i32 * t,
                        pad::PICTURE.y + ty as i32 * t,
                        t as u32,
                        t as u32,
                    );
                    changed = Some(changed.map_or(r, |c| c.union(&r)));
                }
            }
        }
        self.hi.copy_from_slice(px);
        let Some(rect) = changed.map(|r| r.intersect(&self.game_area)) else {
            return;
        };
        paint_hi(
            &mut self.canvas.pixels,
            self.canvas.width as usize,
            &self.hi,
            rect,
        );
        self.present(cx, rect, self.quick(), false);
    }

    /// The console's own screen, `px` (panel dots): the tiles of it that changed are
    /// marked, to go to the panel with [`flush`](Self::flush).
    pub fn look_screen(&mut self, cx: &mut Ctx, _now_ms: u64, px: &[u8]) {
        if !self.on_hi {
            self.switch(cx, Pic::Screen(px));
            return;
        }
        let mut changes = 0;
        for ty in 0..ROWS {
            for tx in 0..COLS {
                let differs = (0..HI_TILE).any(|y| {
                    let o = (ty * HI_TILE + y) * HI_W + tx * HI_TILE;
                    self.hi[o..o + HI_TILE] != px[o..o + HI_TILE]
                });
                if differs {
                    self.send.mark(ty * COLS + tx);
                    changes += 1;
                }
            }
        }
        self.send.looked(changes);
        self.hi.copy_from_slice(px);
    }

    /// A new picture of the game, put in `next` by `fill`: the tiles of it that changed are
    /// marked, to go to the panel with [`flush`](Self::flush).
    pub fn look(
        &mut self,
        cx: &mut Ctx,
        _now_ms: u64,
        size: (usize, usize),
        fill: impl FnOnce(&mut [u8]),
    ) {
        self.tally[0] += 1;
        let resized = self.next.len() != size.0 * size.1;
        self.next.resize(size.0 * size.1, 255);
        fill(&mut self.next);
        if self.on_hi || resized {
            // From the console's own screen to the game's: all of it at once.
            self.grey.copy_from_slice(&self.next);
            self.on_hi = false;
            self.paint_all();
            self.present(cx, self.game_area, self.quick(), false);
            self.send.redrawn(&tusche::Frame {
                pixels: &self.canvas.pixels,
                width: self.canvas.width as usize,
                height: self.canvas.height as usize,
            });
            return;
        }
        let (old, new) = (&self.grey, &self.next);
        let v = pad::View::of(size.0, size.1);
        let w = v.w;
        let mut changes = 0;
        for ty in 0..ROWS {
            let (y0, y1) = v.dots_down(ty * HI_TILE, (ty + 1) * HI_TILE);
            let band = y0 * w..y1 * w;
            if old[band.clone()] == new[band] {
                // Most pictures change in a few places: a whole row of tiles at once.
                continue;
            }
            for tx in 0..COLS {
                let (x0, x1) = v.dots_across(tx * HI_TILE, (tx + 1) * HI_TILE);
                let differs = (y0..y1).any(|y| {
                    let o = y * w;
                    old[o + x0..o + x1] != new[o + x0..o + x1]
                });
                if differs {
                    self.send.mark(ty * COLS + tx);
                    changes += 1;
                }
            }
        }
        self.send.looked(changes);
        self.whole = changes * 2 >= COLS * ROWS;
        std::mem::swap(&mut self.grey, &mut self.next);
    }

    /// Send the tiles that are due: see [`Sender`]. They are painted into the canvas
    /// first; those drawn by a full redraw go in the mode that also drives a pixel from
    /// a grey, then in the quickest.
    pub fn flush(&mut self, cx: &mut Ctx, now_ms: u64) {
        // The options' MOTION. QUICK and BY SPEED: a tile may go at every look, and an
        // update is counted in flight for little more than the panel takes.
        let pace = pace_now();
        if *self.send.sender().pace() != pace {
            self.send.sender().set_pace(pace);
        }
        self.send.set_options(options());
        let width = self.canvas.width as usize;
        let area = self.shown_area();
        self.send
            .set_clip(Some(tusche::Rect::new(area.x, area.y, area.w, area.h)));
        let (grey, hi, on_hi) = (&self.grey, &self.hi, self.on_hi);
        let whole = std::mem::take(&mut self.whole) && !on_hi;
        let began = std::time::Instant::now();
        if whole {
            pad::paint(&mut self.canvas.pixels, width, grey, area);
        }
        let mut panel = tusche_rosie::Display::new(cx, self.quick());
        let went = self.send.flush(
            now_ms,
            &mut panel,
            &mut self.canvas.pixels,
            width,
            |_, tile, _, pixels| {
                let rect = Rect::new(tile.x, tile.y, tile.w, tile.h).intersect(&area);
                if whole {
                    // Painted already.
                } else if on_hi {
                    paint_hi(pixels, width, hi, rect);
                } else {
                    pad::paint(pixels, width, grey, rect);
                }
            },
        );
        match went {
            tusche::present::Flush::Sent { .. } | tusche::present::Flush::Rested { .. } => {
                self.tally[1] += 1;
                self.tally_us += began.elapsed().as_micros() as u64;
            }
            tusche::present::Flush::Full => self.tally[2] += 1,
            _ => {}
        }
    }

    /// Nothing waits to go to the panel.
    pub fn at_rest(&self) -> bool {
        self.send.at_rest()
    }
}

/// Tiles across and down the picture's area, of 40 panel dots (8 of the Game Boy's dots).
pub const COLS: usize = W / TILE;
pub const ROWS: usize = H / TILE;

/// How the picture is sent (Tusche's sender):
///
/// - a tile again only when the panel has shown it whole (0.12 s, what the quick mode
///   takes);
/// - a change of 35 % of the tiles is a new screen: it goes out whole, once the picture
///   has stood still for a look (the game finished drawing it) or after 0.1 s;
/// - the driver takes 64 updates in flight: at most 32 are counted, each for 0.3 s;
/// - when the panel takes no more (it is cold, or busy), nothing is sent for 80 ms, then
///   twice as long each time it is still full, up to 640 ms; then everything that waited
///   goes as one picture;
/// - at most six rectangles a step.
const PACE: tusche::Pace = tusche::Pace {
    gap_ms: 120,
    big_percent: 35,
    settle_ms: Some(100),
    max_in_flight: 32,
    flight_ms: 300,
    backoff_ms: 80,
    backoff_most_ms: 640,
    max_rects: 6,
    leave: Leave::First,
};

/// The pace by the options' MOTION. QUICK and BY SPEED: a tile may go at every look, and
/// so may a picture that changes all over (a map that scrolls is never held until it
/// stands still: held, it moved ten times a second however often it was looked at). An
/// update is counted in flight for what the panel takes over it, and a look goes out as
/// at most three rectangles, so the driver's 64 are not used up.
fn pace_now() -> tusche::Pace {
    if quick_looks() {
        tusche::Pace {
            gap_ms: 14,
            settle_ms: None,
            flight_ms: if direct() { 220 } else { 430 },
            max_in_flight: 48,
            max_rects: 3,
            ..PACE
        }
    } else {
        PACE
    }
}

/// Which tiles of the picture go to the panel when: a Tusche presenter, with [`PACE`].
///
/// - **A small change goes out at once**: a tile that stood still (a button was pressed, a
///   cursor moved) is sent the moment it changes; one that keeps changing is sent again
///   only when the panel has shown it whole ([`TILE_GAP_MS`]). Changed tiles that touch
///   go out together, when all of them are ready: a character is never shown half moved.
/// - **A new screen goes out whole.** When much of the picture changes at once (a battle
///   begins, a menu opens, the screen flashes or scrolls) the tiles would otherwise go out
///   at different moments, each when it is ready, and the panel shows a patchwork of two
///   pictures for a while. Instead the whole change waits until every tile in it is ready
///   and the game has finished drawing (the picture stood still for a look, or
///   [`BIG_HOLD_MS`] passed), and goes out as one picture.
/// - **Never too many in flight**: the driver refuses more than 64 updates at once.
pub type Sender = Presenter;

/// A sender for the picture in [`pad::PICTURE`], in tiles of 40 panel dots. Every tile
/// that is due goes out (the panel drives only the dots that changed); after the panel
/// was full, all that waited goes as one rectangle.
fn sender() -> Sender {
    let p = pad::PICTURE;
    Presenter::new(
        tusche::Rect::new(p.x, p.y, p.w, p.h),
        HI_TILE as u32,
        PACE,
        options(),
    )
}

/// How the presenter sends, by the options' MOTION.
fn options() -> Options {
    Options {
        skip_unchanged: false,
        whole_after_full: true,
        by_speed: by_speed().then_some(BySpeed {
            dot_ms: 120,
            turn_percent: 0,
        }),
        direct: direct(),
        ..Options::default()
    }
}

/// The console's own screen `hi` into `rect` of the screen.
fn paint_hi(pixels: &mut [u8], width: usize, hi: &[u8], rect: Rect) {
    for y in rect.y..rect.bottom() {
        let sy = (y - pad::PICTURE.y) as usize;
        let sx = (rect.x - pad::PICTURE.x) as usize;
        let o = y as usize * width + rect.x as usize;
        pixels[o..o + rect.w as usize]
            .copy_from_slice(&hi[sy * HI_W + sx..sy * HI_W + sx + rect.w as usize]);
    }
}

/// What is held, and when the game's next picture is due.
#[derive(Default)]
pub struct Pace {
    /// Fingers on the glass: their ids and the buttons under them.
    pub touches: Vec<(u32, u16)>,
    pub keys: u16,
    /// Pictures a tapped button stays down for yet.
    pub latch: [u8; button::COUNT],
    pub next: u64,
    pub clock_s: u64,
    /// Pictures run, for turbo's beat.
    pub turbo: u32,
    /// Pictures run since `since` (us), and from them how fast the game runs, in
    /// hundredths of its own speed: worked out once a second.
    pub ran: u64,
    pub since: u64,
    pub speed: Option<u32>,
    /// And in tenths of a picture a second.
    pub fps10: Option<u32>,
    /// With the speed, where the time went (see [`detail`]).
    pub detail: Option<String>,
    /// The game takes the second core nearly all its time: its picture is looked at less
    /// often (see [`SHOW_PRESSED_MS`]).
    pub pressed: bool,
    /// With QUICK, how often it is looked at.
    pub looks: Looks,
}

impl Pace {
    pub fn held(&self) -> u16 {
        self.touches.iter().fold(self.keys, |b, t| b | t.1)
    }

    /// Let go of everything: what is held now holds nothing until it moves or is pressed
    /// again (a finger that chose a game is still on A when it starts).
    pub fn release(&mut self) {
        self.touches.iter_mut().for_each(|t| t.1 = 0);
        self.keys = 0;
        self.latch = [0; button::COUNT];
    }

    /// Mark `bits` as only just pressed.
    pub fn press(&mut self, bits: u16) {
        for (i, l) in self.latch.iter_mut().enumerate() {
            if bits & 1 << i != 0 {
                *l = HOLD_FRAMES;
            }
        }
    }

    /// Run the pictures that are due at `now` (us), and look at the last of them when the
    /// picture is due.
    #[allow(clippy::too_many_arguments)]
    pub fn frames(
        &mut self,
        s: &mut Session,
        show: &mut Show,
        cx: &mut Ctx,
        set: &Settings,
        now: u64,
        sim: bool,
        unix0: i64,
    ) {
        if now < self.next {
            return;
        }
        // As many pictures as the time that passed; a reader that cannot keep up lets the
        // game run slow rather than ever further behind.
        let mut n = (now - self.next) / FRAME_US + 1;
        let most = if sim { 100_000 } else { 5 };
        if n > most {
            n = most;
            self.next = now + FRAME_US;
        } else {
            self.next += n * FRAME_US;
        }
        let mut clock = None;
        if self.clock_s != now / 1_000_000 {
            self.clock_s = now / 1_000_000;
            clock = Some(unix0 + (now / 1_000_000) as i64);
        }
        let total = n * if s.fast { set.speed as u64 } else { 1 };
        let held = self.held();
        // The picture is looked at and sent at a steady pace, not with every picture of
        // the game: sent sixty times a second, an animation that changes the whole screen
        // (a battle) has the panel's updates all in flight within a few pictures, and then
        // nothing goes out until they are done: a jolt. The pictures between are run
        // without being drawn, which is much quicker. A button shows at once.
        let now_ms = now / 1000;
        let look = show.poke || now_ms >= show.due_ms;
        let mut buttons = Vec::with_capacity(total as usize);
        for _ in 0..total {
            let mut b = pressed(held, &self.latch);
            // Turbo: a held A or B goes up and down, two pictures each (15 times a second).
            if (self.turbo / 2) % 2 == 1 {
                if set.turbo_a {
                    b &= !button::A;
                }
                if set.turbo_b {
                    b &= !button::B;
                }
            }
            self.turbo = self.turbo.wrapping_add(1);
            if set.swap_ab {
                // The A button is the game's B, and B its A.
                let (a, bb) = (b & button::A != 0, b & button::B != 0);
                b &= !(button::A | button::B);
                b |= if a { button::B } else { 0 } | if bb { button::A } else { 0 };
            }
            buttons.push(b);
            self.latch.iter_mut().for_each(|l| *l = l.saturating_sub(1));
        }
        // The second core runs these pictures while this one shows the last it ran (one
        // look later than it was drawn: a sixtieth of a second or so). In the sim the
        // pictures are shown as they are run, so a script sees what it did.
        // How fast it runs: the pictures run in the last second against the second.
        self.ran += total;
        if self.since == 0 || now < self.since {
            (self.since, self.ran) = (now, 0);
        } else if now - self.since >= 1_000_000 {
            let took = now - self.since;
            self.speed = Some(((self.ran * FRAME_US * 100 + took / 2) / took) as u32);
            self.fps10 = Some(((self.ran * 10_000_000 + took / 2) / took) as u32);
            // Hard pressed: the second core's time a picture near all there is (and until
            // well under it again, as being looked at less often is what brings it under).
            let each = s.load.us / self.ran.max(1);
            self.pressed = each > 15_000 || (self.pressed && each > 12_000);
            // A second with a pause in it says nothing of the reader.
            if took < 1_500_000 && !s.fast {
                self.looks
                    .second(self.speed.unwrap_or(100), each, looks_top());
            }
            self.detail = detail(&std::mem::take(&mut s.load), self.ran.max(1));
            // And how the picture went: the MOTION (Q, B or S; D with DIRECT DRIVE), how
            // often it is looked at (ms), in the second the looks, the times something
            // went to the panel and the times the panel took no more, and the ms one that
            // went took the first core (made into dots and handed to the panel).
            let [looks, went, full] = std::mem::take(&mut show.tally);
            // (What one that went took, in ms.)
            let each = std::mem::take(&mut show.tally_us) / went.max(1) as u64;
            let per = |n: u32| (n as u64 * 1_000_000 + took / 2) / took;
            self.detail = self.detail.take().map(|d| {
                format!(
                    "{d}\n{}{} {} L{} U{} F{} T{}.{}",
                    match (by_speed(), quick_looks()) {
                        (true, _) => "B",
                        (_, true) => "Q",
                        _ => "S",
                    },
                    if direct() { "D" } else { "" },
                    if quick_looks() {
                        self.looks.every_ms(looks_top())
                    } else if self.pressed {
                        SHOW_PRESSED_MS
                    } else {
                        SHOW_EVERY_MS
                    },
                    per(looks),
                    per(went),
                    per(full),
                    each / 1000,
                    each % 1000 / 100,
                )
            });
            (self.since, self.ran) = (now, 0);
        }
        let told = self.readout(set.speed_view);
        s.settle();
        show_drawn(s, show, cx, now_ms, set.speed, told.clone());
        s.lend(buttons, look, clock);
        if look {
            show.poke = false;
            // A game that takes the second core all its time is looked at less often: a
            // picture drawn costs it several run undrawn, and the panel shows no more.
            show.due_ms = now_ms
                + if quick_looks() {
                    self.looks.every_ms(looks_top())
                } else if self.pressed {
                    SHOW_PRESSED_MS
                } else {
                    show_every()
                };
        }
        if sim {
            s.settle();
            show_drawn(s, show, cx, now_ms, set.speed, told);
        }
    }
}

/// The picture the second core last drew, to the panel.
fn show_drawn(
    s: &mut Session,
    show: &mut Show,
    cx: &mut Ctx,
    now_ms: u64,
    speed: u32,
    told: Option<String>,
) {
    if let Some(mut grey) = s.drawn.take() {
        let size = s.gb().size();
        if s.fast {
            fast_effect(&mut grey, size, speed, now_ms / FAST_STEP_MS);
        }
        if let Some((p, t0)) = &s.popup {
            crate::popup::draw(&mut grey, size, p, now_ms.saturating_sub(*t0));
        }
        if let Some(t0) = s.flash {
            if !snap_effect(&mut grey, size, now_ms.saturating_sub(t0)) {
                s.flash = None;
            }
        }
        if let Some(text) = &told {
            speed_mark(&mut grey, size, text);
        }
        show.look(cx, now_ms, size, |b| b.copy_from_slice(&grey));
    }
}

/// Where the second core's time went, for the Advance, a picture of the game on average,
/// in six short lines after the speed:
/// "21.4 C0 R": its milliseconds (16.7 is all there are), the blocks made in the second,
/// and R when it recompiles;
/// "I3 D12 M40 X2 T5": in hundreds, the instructions the interpreter ran between blocks,
/// the blocks the dispatcher called, the slow ways through the bus and the instructions
/// blocks gave the interpreter; then the pages of code written to (not in hundreds);
/// "J12.1 S3.0 E1.0 N0.5": of the milliseconds, those in blocks, of those the ones in the
/// slow ways through the bus, those in the events and those interpreting between blocks;
/// "P2.2 Z0.4 A0.1 K1400": those drawing, those keeping moments and greys, those in the
/// rest (cheats, achievements), and the code made (KB);
/// "R15.9 W900": those of the core's whole run (what J, E, N and P leave of it is the
/// dispatcher's), and what reading the clock costs here (ns); then, of the slow ways'
/// milliseconds, those in the bus itself;
/// "G20 H8 V3 O0 F5": the slow ways through the bus by kind, in hundreds: the cartridge,
/// the registers, video memory and the rest; then, of the blocks made in the second,
/// those made inside another block.
pub fn detail(load: &Load, pictures: u64) -> Option<String> {
    let on = load.recompiles?;
    let ms10 = load.us / pictures / 100;
    let [i, d, m, x, c, rom, io, video, other, within] = load.tally;
    let h = |n: u64| (n / pictures + 50) / 100;
    let ms = |ns: u64| {
        let t = ns / pictures / 100_000;
        format!("{}.{}", t / 10, t % 10)
    };
    let [j, sl, p, run, ev, int, _, read] = load.spent_ns;
    // What reading the clock costs here (ns), which the timed parts each carry a little of.
    let t = std::time::Instant::now();
    for _ in 0..32 {
        std::hint::black_box(std::time::Instant::now());
    }
    let clock = t.elapsed().as_nanos() as u64 / 32;
    // The rest of the second core's time: cheats, achievements, the buttons.
    let rest = (load.us * 1000).saturating_sub(run + load.kept_us * 1000);
    Some(format!(
        "{}.{} C{}{}\nI{} D{} M{} X{} T{}\nJ{} S{} E{} N{}\nP{} Z{} A{} K{}\nR{} W{} Q{}\nG{} H{} V{} O{} F{}",
        ms10 / 10,
        ms10 % 10,
        c,
        if on { " R" } else { "" },
        h(i),
        h(d),
        h(m),
        h(x),
        load.dirtied / pictures,
        ms(j),
        ms(sl),
        ms(ev),
        ms(int),
        ms(p),
        ms(load.kept_us * 1000),
        ms(rest),
        load.code_kb,
        ms(run),
        clock,
        ms(read),
        h(rom),
        h(io),
        h(video),
        h(other),
        within
    ))
}

/// The ways the speed can be shown (see `Settings::speed_view`).
pub const SPEED_VIEWS: [&str; 4] = ["OFF", "SIMPLE", "FPS", "ADVANCED"];

impl Pace {
    /// How fast the game runs, as `view` shows it (see `Settings::speed_view`), once it
    /// has run a second: "100%", "59.7 FPS", or "100%" and after it, a line each, where
    /// the time went when the core says (see [`detail`]).
    pub fn readout(&self, view: u8) -> Option<String> {
        let pct = self.speed?;
        match view {
            1 => Some(format!("{pct}%")),
            2 => self.fps10.map(|f| format!("{}.{} FPS", f / 10, f % 10)),
            3 => Some(match &self.detail {
                Some(d) => format!("{pct}% {d}"),
                None => format!("{pct}%"),
            }),
            _ => None,
        }
    }
}

/// `text` (a line or more) in the bottom right corner of the game's picture.
pub fn speed_mark(grey: &mut [u8], (w, h): (usize, usize), text: &str) {
    let mut c = Canvas::new(w as u32, h as u32);
    c.pixels.copy_from_slice(grey);
    let lines: Vec<&str> = text.lines().collect();
    let tw = lines
        .iter()
        .map(|l| crate::pixel::width_of(l, 1, true))
        .max()
        .unwrap_or(0);
    let th = lines.len() as i32 * 11 + 2;
    let (x, y) = (w as i32 - tw - 9, h as i32 - th - 3);
    c.fill_rect(Rect::new(x, y, tw as u32 + 6, th as u32), 0);
    c.fill_rect(Rect::new(x + 1, y + 1, tw as u32 + 4, th as u32 - 2), 255);
    for (n, l) in lines.iter().enumerate() {
        crate::pixel::text_of(&mut c, l, x + 3, y + 3 + n as i32 * 11, 1, 0, true);
    }
    grey.copy_from_slice(&c.pixels);
}

/// A screenshot taken, on the game's picture `t` ms after: a white flash, then "SAVED" in
/// its top left corner for a moment. Whether there is still something to show.
pub fn snap_effect(grey: &mut [u8], (w, h): (usize, usize), t: u64) -> bool {
    if t < 100 {
        grey.fill(255);
        return true;
    }
    if t >= 1600 {
        return false;
    }
    let mut c = Canvas::new(w as u32, h as u32);
    c.pixels.copy_from_slice(grey);
    let text = "\u{2605} SAVED";
    let tw = crate::pixel::width_of(text, 1, true);
    c.fill_rect(Rect::new(3, 3, tw as u32 + 6, 13), 0);
    c.fill_rect(Rect::new(4, 4, tw as u32 + 4, 11), 255);
    crate::pixel::text_of(&mut c, text, 6, 6, 1, 0, true);
    grey.copy_from_slice(&c.pixels);
    true
}

/// How often fast forward's effect changes (ms).
pub const FAST_STEP_MS: u64 = 120;

/// Fast forward on the game's picture, `w` by `h` greys: a tape run on, as the rewind's
/// is run back (bands of it torn sideways, streaks across it, different at each `step`),
/// and ▶▶ and the speed in its top right corner.
pub fn fast_effect(grey: &mut [u8], (w, h): (usize, usize), speed: u32, step: u64) {
    let mut seed = (step as u32).wrapping_mul(2_654_435_761) ^ 0x51ED_270B;
    let mut next = |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n.max(1)
    };
    let sixth = (w / 40).max(1);
    for _ in 0..4 {
        let y0 = next(h as u32) as usize;
        let rows = 2 + next(6) as usize;
        let by = sixth + next(3 * sixth as u32) as usize;
        for y in y0..(y0 + rows).min(h) {
            grey[y * w..(y + 1) * w].rotate_left(by % w);
        }
    }
    for _ in 0..3 {
        let y = next(h as u32) as usize;
        let v = if next(2) == 0 { 255 } else { 0 };
        grey[y * w..(y + 1) * w].fill(v);
    }
    // ▶▶ and the speed, black in a white box with a black edge.
    let mut c = Canvas::new(w as u32, h as u32);
    c.pixels.copy_from_slice(grey);
    let text = format!("\u{25b6}\u{25b6}\u{d7}{speed}");
    let tw = crate::pixel::width_of(&text, 1, true);
    let (bw, bh) = (tw + 6, 7 + 6);
    let (bx, by) = (w as i32 - bw - 3, 3);
    c.fill_rect(Rect::new(bx, by, bw as u32, bh as u32), 0);
    c.fill_rect(Rect::new(bx + 1, by + 1, bw as u32 - 2, bh as u32 - 2), 255);
    crate::pixel::text_of(&mut c, &text, bx + 3, by + 3, 1, 0, true);
    grey.copy_from_slice(&c.pixels);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map that scrolls changes all over at every look. How many pictures of it reach
    /// the panel in a second, by the MOTION.
    fn scrolled_in_a_second(quick: bool, sixty: bool) -> usize {
        set_motion(quick, sixty, false, 0);
        let mut send = sender();
        send.sender().set_pace(pace_now());
        let (w, h) = (1072usize, 1448usize);
        let mut pixels = vec![0u8; w * h];
        let mut panel = tusche::Recorder::default();
        let step = show_every();
        let mut now = 1000;
        // The first picture, then a second of scrolling.
        for look in 0..=(1000 / step) {
            for i in 0..COLS * ROWS {
                send.mark(i);
            }
            send.looked(COLS * ROWS);
            send.flush(now, &mut panel, &mut pixels, w, |_, _, _, _| {});
            if look == 0 {
                panel.calls.clear();
            }
            now += step;
        }
        set_motion(false, false, false, 0);
        panel.calls.len()
    }

    #[test]
    fn a_game_that_runs_slow_is_looked_at_less_often() {
        let mut l = Looks::default();
        assert_eq!(l.every_ms(1), 33);
        // Slow at every other picture and at every third: every fourth it keeps up with.
        l.second(75, 16_000, 1);
        l.second(90, 14_000, 1);
        assert_eq!(l.every_ms(1), 67);
        // With no time to spare it stays.
        for _ in 0..10 {
            l.second(100, 12_000, 1);
        }
        assert_eq!(l.every_ms(1), 67);
        // With time to spare for three seconds, more often is tried; it is slow again,
        // and the next try waits six.
        for _ in 0..3 {
            l.second(100, 9_000, 1);
        }
        assert_eq!(l.every_ms(1), 50);
        l.second(88, 15_000, 1);
        assert_eq!(l.every_ms(1), 67);
        for _ in 0..5 {
            l.second(100, 9_000, 1);
        }
        assert_eq!(l.every_ms(1), 67);
        l.second(100, 9_000, 1);
        assert_eq!(l.every_ms(1), 50);
        // This time it holds, and the wait is three again.
        for _ in 0..3 {
            l.second(100, 9_000, 1);
        }
        assert_eq!(l.every_ms(1), 33);
        // Never less often than ten times a second.
        for _ in 0..9 {
            l.second(50, 20_000, 1);
        }
        assert_eq!(l.every_ms(1), 100);
        // Every picture of the game only where it is asked for, and with more to spare.
        let mut l = Looks::default();
        assert_eq!(l.every_ms(0), 16);
        l.second(80, 15_000, 0);
        assert_eq!(l.every_ms(0), 33);
        for _ in 0..5 {
            l.second(100, 9_000, 0);
        }
        assert_eq!(l.every_ms(0), 33);
        for _ in 0..3 {
            l.second(100, 7_000, 0);
        }
        assert_eq!(l.every_ms(0), 16);
        // At it, it stays while the game keeps its speed, and not when it is not asked for.
        l.second(100, 14_000, 0);
        assert_eq!(l.every_ms(0), 16);
        l.second(100, 14_000, 1);
        assert_eq!(l.every_ms(1), 33);
    }

    #[test]
    fn a_scrolling_map_goes_out_at_every_look_with_quick() {
        let steady = scrolled_in_a_second(false, false);
        let quick = scrolled_in_a_second(true, false);
        let sixty = scrolled_in_a_second(true, true);
        assert!((5..=10).contains(&steady), "{steady}");
        assert!((29..=32).contains(&quick), "{quick}");
        assert!(sixty >= 58, "{sixty}");
    }

    #[test]
    fn a_tap_lasts_and_opposites_cancel() {
        let mut latch = [0u8; button::COUNT];
        latch[4] = 2;
        assert_eq!(pressed(0, &latch), button::A);
        assert_eq!(
            pressed(button::LEFT | button::RIGHT | button::B, &latch),
            button::A | button::B
        );
        // A direction held wins over one only just tapped.
        latch[0] = 1;
        assert_eq!(pressed(button::UP, &latch), button::UP | button::A);
        assert_eq!(pressed(0, &latch), button::RIGHT | button::A);
    }

    #[test]
    fn the_rewind_goes_back_and_plays_on_from_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::open(&Game::practice(), dir.path(), 1000).unwrap();
        for _ in 0..REWIND_FRAMES * 4 {
            s.step(button::RIGHT, false);
        }
        assert_eq!(s.rewind.len(), 4);
        let back = s.rewind[1].grey.clone();
        // A moment is the picture it was kept with.
        s.rewind_to(1).unwrap();
        assert_eq!(s.shot(), back);
        assert_eq!(s.rewind.len(), 2);
        // Every moment is kept small enough for two minutes of them.
        assert!(
            s.rewind[0].state.len() < 200_000,
            "{}",
            s.rewind[0].state.len()
        );
        for _ in 0..REWIND_FRAMES as usize * (REWIND_KEEP + 5) {
            s.step(0, false);
        }
        assert_eq!(s.rewind.len(), REWIND_KEEP);
    }

    #[test]
    fn the_second_core_runs_the_pictures_as_this_one_would() {
        let dir = tempfile::tempdir().unwrap();
        let mut here = Session::open(&Game::practice(), dir.path(), 1000).unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut there = Session::open(&Game::practice(), other.path(), 1000).unwrap();
        let buttons: Vec<u16> = (0..75)
            .map(|i| if i < 40 { button::RIGHT } else { button::DOWN })
            .collect();
        for (i, b) in buttons.iter().enumerate() {
            here.step(*b, i + 1 == buttons.len());
        }
        // Lent in two batches, the first not drawn.
        there.lend(buttons[..30].to_vec(), false, None);
        there.lend(buttons[30..].to_vec(), true, Some(5000));
        there.settle();
        assert_eq!(there.drawn.take(), Some(here.shot()));
        assert_eq!(there.shot(), here.shot());
        assert_eq!(there.rewind.len(), here.rewind.len());
        assert_eq!(there.rewind[1].grey, here.rewind[1].grey);
        // Held: nothing is left to show.
        there.lend(vec![0; 5], true, None);
        there.hold();
        assert!(there.drawn.is_none());
    }

    #[test]
    fn the_moment_and_the_slots_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let game = Game::practice();
        let mut s = Session::open(&game, dir.path(), 1000).unwrap();
        s.gb().set_buttons(button::RIGHT);
        for _ in 0..30 {
            s.gb().run_frame(true);
        }
        let there = s.shot();
        s.save_slot(1, 1500);
        s.gb().set_buttons(button::DOWN);
        for _ in 0..10 {
            s.gb().run_frame(true);
        }
        let further = s.shot();
        assert_ne!(there, further);
        s.played_us = 125_000_000;
        s.keep(2000);

        // Opened again, it is where it was left.
        let mut again = Session::open(&game, dir.path(), 3000).unwrap();
        assert_eq!(again.shot(), further);
        assert_eq!(
            (again.meta.seconds, again.meta.last_played, again.meta.slots),
            (125, 2000, [None, Some(1500), None])
        );
        assert_eq!(again.slot_shot(1).unwrap(), there);
        assert!(again.load_slot(0).is_err());
        again.load_slot(1).unwrap();
        assert_eq!(again.shot(), there);
        // Started over, the figure is back in the middle.
        again.restart(3000).unwrap();
        assert_ne!(again.shot(), there);
    }
}
