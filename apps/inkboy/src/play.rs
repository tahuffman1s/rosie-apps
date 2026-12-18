//! Playing: the game with its saves and its rewind, and how its picture goes to the panel.
//!
//! The picture is shown in the screen mode for games (`rosie_app::game`): a tile of the
//! picture that changes goes to the panel at once, in the quick two-tone mode, without
//! waiting for the rest of the panel. It stays in black and white dots even when it stands
//! still: it is never cleaned up into greys, which would hold the next change back while
//! the panel leaves them. The console's own screens (the shelf, the menus) are pictures of
//! the same size and go the same way.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use rosie_app::game::GameScreen;
use rosie_app::rosie_platform::{Refresh, Waveform};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;

use crate::art::{self, Art};
use crate::core::{button, GameBoy, H, W};
use crate::pad;
use crate::shelf::{read_shot, Game, Meta, Saves, Settings, Writer};

/// One picture of the game, in microseconds (59.73 a second).
pub const FRAME_US: u64 = 16_743;
/// A touch shorter than this many pictures still counts as a press this long.
pub const HOLD_FRAMES: u8 = 3;
/// How often the game's picture is looked at and sent to the panel (ms): about as often
/// as the panel's quick mode can start a new picture of a part of the screen, and seldom
/// enough that its updates in flight never run out.
pub const SHOW_EVERY_MS: u64 = 40;
/// The rewind keeps a moment every this many pictures of the game (half a second), and
/// this many of them (two minutes).
pub const REWIND_FRAMES: u32 = 30;
pub const REWIND_KEEP: usize = 240;
/// The most memory the rewind takes (bytes): a game with a big memory keeps fewer moments.
const REWIND_BYTES: usize = 32 << 20;

/// A moment of the game the rewind can go back to, and its picture.
pub struct Moment {
    pub state: Vec<u8>,
    pub grey: Vec<u8>,
}

pub struct Session {
    pub game: Game,
    pub gb: GameBoy,
    pub saves: Saves,
    pub meta: Meta,
    /// Fast forward is on.
    pub fast: bool,
    /// Why the game stopped by itself, to say on the pause screen.
    pub note: Option<String>,
    played_us: u64,
    /// The files are written by this, off the game's way.
    writer: Writer,
    /// The app's data folder.
    data: PathBuf,
    /// The game's art, once it is had; and where it comes from meanwhile.
    pub art: Option<Art>,
    art_rx: Option<Receiver<Art>>,
    art_asked: bool,
    /// The moments of the last minutes, oldest first.
    pub rewind: VecDeque<Moment>,
    /// Pictures of the game since the last moment was kept.
    since: u32,
}

fn boot(game: &Game, saves: &Saves) -> Result<GameBoy, String> {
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
    GameBoy::new(rom, sav.as_deref()).map_err(|e| e.text())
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
        Ok(Session {
            game: game.clone(),
            gb,
            saves,
            meta,
            fast: false,
            note: None,
            played_us: 0,
            writer: Writer::default(),
            data: data.to_path_buf(),
            art: None,
            art_rx: None,
            art_asked: false,
            rewind: VecDeque::new(),
            since: 0,
        })
    }

    /// Run one picture of the game, drawn when `draw` (or when a moment is kept of it).
    pub fn step(&mut self, buttons: u8, draw: bool) {
        self.gb.set_buttons(buttons);
        self.since += 1;
        let moment = self.since >= REWIND_FRAMES;
        self.gb.run_frame(draw || moment);
        if moment {
            self.remember();
        }
    }

    /// Keep this moment for the rewind.
    pub fn remember(&mut self) {
        self.since = 0;
        let state = self.gb.save_state();
        let grey = self.shot();
        let each = state.len() + grey.len();
        let most = (REWIND_BYTES / each.max(1)).clamp(2, REWIND_KEEP);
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
        let m = self.rewind.get(i).ok_or("No such moment.")?;
        self.gb.load_state(&m.state).map_err(|e| e.text().to_string())?;
        self.rewind.truncate(i + 1);
        self.since = 0;
        Ok(())
    }

    /// Start looking for the game's art, once.
    pub fn ask_art(&mut self) {
        if !self.art_asked {
            self.art_asked = true;
            // Kept from before: there at once, so the label is drawn once, with it.
            self.art = art::kept_label(&self.game, &self.data);
            if self.art.is_none() {
                self.art_rx = art::start(&self.game, self.gb.title(), &self.data);
            }
        }
    }

    /// The art, if it arrived since the last call.
    pub fn new_art(&mut self) -> bool {
        match self.art_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(a)) => {
                self.art = Some(a);
                self.art_rx = None;
                true
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.art_rx = None;
                false
            }
            _ => false,
        }
    }

    /// The picture now, as greys.
    pub fn shot(&self) -> Vec<u8> {
        let mut out = vec![0; W * H];
        self.gb.grey(&mut out);
        out
    }

    /// The game's own save, when it changed: written soon, without waiting for it.
    pub fn keep_battery(&mut self) {
        if let Some(sav) = self.gb.changed_save() {
            self.writer.write(self.saves.battery(), sav);
        }
    }

    fn put_meta(&self) {
        let bytes = serde_json::to_vec(&self.meta).unwrap_or_default();
        self.writer.write(self.saves.meta_file(), bytes);
    }

    /// Everything, to be written soon: the game goes on meanwhile.
    pub fn keep_soon(&mut self, now: i64) {
        self.keep_battery();
        self.writer.write(self.saves.auto(), self.gb.save_state());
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
        self.writer.write(self.saves.slot(n), self.gb.save_state());
        self.writer.write(self.saves.slot_shot(n), self.shot());
        self.meta.slots[n] = Some(now);
        self.put_meta();
        self.writer.flush();
    }

    pub fn load_slot(&mut self, n: usize) -> Result<(), String> {
        self.writer.flush();
        let state = std::fs::read(self.saves.slot(n)).map_err(|_| "EMPTY".to_string())?;
        self.gb.load_state(&state).map_err(|e| e.text().to_string())?;
        self.rewind.clear();
        self.since = 0;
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
        self.gb = gb;
        self.rewind.clear();
        self.since = 0;
        Ok(())
    }
}

/// The buttons the game sees: what is held, plus what was only just tapped. Opposite
/// directions never go down together (a real pad cannot, and games misbehave).
pub fn pressed(held: u8, latch: &[u8; 8]) -> u8 {
    let tapped = (0..8)
        .filter(|i| latch[*i] > 0)
        .fold(0u8, |b, i| b | 1 << i);
    let dirs = if held & 0x0F != 0 {
        held & 0x0F
    } else {
        tapped & 0x0F
    };
    let mut out = (held | tapped) & 0xF0 | dirs;
    if out & (button::LEFT | button::RIGHT) == button::LEFT | button::RIGHT {
        out &= !(button::LEFT | button::RIGHT);
    }
    if out & (button::UP | button::DOWN) == button::UP | button::DOWN {
        out &= !(button::UP | button::DOWN);
    }
    out
}

/// A key of a USB keyboard as game buttons: arrows, Z and X (B and A), Enter (Start),
/// Backspace or right Shift (Select).
pub fn typed_button(code: u16) -> u8 {
    match code {
        106 => button::RIGHT,
        105 => button::LEFT,
        103 => button::UP,
        108 => button::DOWN,
        45 => button::A,
        44 => button::B,
        28 | 96 => button::START,
        14 | 54 => button::SELECT,
        _ => 0,
    }
}

/// A tile of the picture, in game dots: the game's own tile size, 40 dots of the panel.
pub const TILE: usize = 8;

/// The screen while the console is on: its front, and the picture on its screen.
pub struct Show {
    pub canvas: Canvas,
    /// The picture as last looked at, as greys.
    grey: Vec<u8>,
    /// The new picture, before it is compared with `grey` (kept to spare an allocation a
    /// picture).
    next: Vec<u8>,
    /// The picture on the panel: what goes out when, and how (`rosie_app::game`).
    pub screen: GameScreen,
    /// When the game's picture is next looked at (ms).
    pub due_ms: u64,
    /// A button went down: the next picture is looked at at once, whenever it is due.
    pub poke: bool,
    /// The buttons drawn pressed.
    pub down: u8,
    /// The panel's quickest mode, for the buttons going down and up (they are black and
    /// white only).
    pub quick: Waveform,
    /// The console's own screen as last looked at (panel dots, black and white), and
    /// whether it is what is shown rather than the game's picture.
    hi: Vec<u8>,
    on_hi: bool,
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
            canvas,
            grey: vec![255; W * H],
            next: vec![255; W * H],
            screen,
            due_ms: 0,
            poke: false,
            down: 0,
            quick,
            hi: vec![255; HI_W * HI_H],
            on_hi: false,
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
    pub fn buttons(&mut self, cx: &mut Ctx, down: u8, fast: bool, speed: u32) {
        if down == self.down {
            return;
        }
        let areas = pad::pressed_areas(self.down, down);
        pad::draw_controls(&mut self.canvas, down, fast, speed);
        self.down = down;
        let list: Vec<Refresh> = areas
            .into_iter()
            .map(|rect| Refresh {
                rect,
                waveform: KEYS,
                full: false,
            })
            .collect();
        let _ = cx.platform_mut().display.present(&self.canvas.frame(), &list);
    }

    /// The console's screen as it is, painted into the canvas whole.
    pub fn paint_all(&mut self) {
        let w = self.canvas.width as usize;
        if self.on_hi {
            paint_hi(&mut self.canvas.pixels, w, &self.hi, pad::PICTURE);
        } else {
            pad::paint(&mut self.canvas.pixels, w, &self.grey, (0, 0, W, H));
        }
    }

    fn take(&mut self, pic: Pic) {
        match pic {
            Pic::Game(grey) => {
                self.grey.copy_from_slice(grey);
                self.next.copy_from_slice(grey);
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
    pub fn everything(&mut self, cx: &mut Ctx, pic: Pic, front: impl FnOnce(&mut Canvas), full: bool) {
        front(&mut self.canvas);
        self.down = 0;
        self.take(pic);
        self.paint_all();
        let all = Rect::new(0, 0, self.canvas.width, self.canvas.height);
        if full {
            self.present(cx, all, Waveform::Gc16, true);
        } else {
            // Around the picture in greys, the picture (black and white) in the quick mode.
            let p = pad::PICTURE;
            let (w, h) = (all.w as i32, all.h as i32);
            let around = [
                Rect::new(0, 0, w as u32, p.y as u32),
                Rect::new(0, p.y, p.x as u32, p.h),
                Rect::new(p.right(), p.y, (w - p.right()) as u32, p.h),
                Rect::new(0, p.bottom(), w as u32, (h - p.bottom()) as u32),
            ];
            let mut list: Vec<Refresh> = around
                .into_iter()
                .map(|rect| Refresh { rect, waveform: Waveform::Gc16, full: false })
                .collect();
            list.push(Refresh { rect: p, waveform: self.quick, full: false });
            let _ = cx.platform_mut().display.present(&self.canvas.frame(), &list);
        }
        self.screen.redrawn();
    }

    /// The console's screen goes from the game's picture to its own or back: all of it at
    /// once, in the quick mode.
    fn switch(&mut self, cx: &mut Ctx, pic: Pic) {
        self.take(pic);
        self.paint_all();
        self.present(cx, pad::PICTURE, self.quick, false);
        self.screen.redrawn();
    }

    /// The console's own screen, `px` (panel dots): the tiles of it that changed are
    /// marked, to go to the panel with [`flush`](Self::flush).
    pub fn look_screen(&mut self, cx: &mut Ctx, now_ms: u64, px: &[u8]) {
        if !self.on_hi {
            self.switch(cx, Pic::Screen(px));
            return;
        }
        for ty in 0..HI_H / HI_TILE {
            for tx in 0..HI_W / HI_TILE {
                let mut differs = false;
                for y in 0..HI_TILE {
                    let o = (ty * HI_TILE + y) * HI_W + tx * HI_TILE;
                    if self.hi[o..o + HI_TILE] != px[o..o + HI_TILE] {
                        differs = true;
                        break;
                    }
                }
                if differs {
                    let r = Rect::new(
                        pad::PICTURE.x + (tx * HI_TILE) as i32,
                        pad::PICTURE.y + (ty * HI_TILE) as i32,
                        HI_TILE as u32,
                        HI_TILE as u32,
                    );
                    self.screen.changed(r, now_ms);
                }
            }
        }
        self.hi.copy_from_slice(px);
    }

    /// A new picture of the game, put in `next` by `fill`: the tiles of it that changed are
    /// marked, to go to the panel with [`flush`](Self::flush).
    pub fn look(&mut self, cx: &mut Ctx, now_ms: u64, fill: impl FnOnce(&mut [u8])) {
        fill(&mut self.next);
        if self.on_hi {
            // From the console's own screen to the game's: all of it at once.
            self.grey.copy_from_slice(&self.next);
            self.on_hi = false;
            self.paint_all();
            self.present(cx, pad::PICTURE, self.quick, false);
            self.screen.redrawn();
            return;
        }
        let (old, new) = (&self.grey, &self.next);
        for ty in 0..H / TILE {
            let band = ty * TILE * W..(ty + 1) * TILE * W;
            if old[band.clone()] == new[band] {
                // Most pictures change in a few places: a whole row of tiles at once.
                continue;
            }
            for tx in 0..W / TILE {
                let differs = (0..TILE).any(|y| {
                    let o = (ty * TILE + y) * W + tx * TILE;
                    old[o..o + TILE] != new[o..o + TILE]
                });
                if differs {
                    let r = Rect::new(
                        pad::PICTURE.x + (tx * TILE) as i32 * pad::SCALE,
                        pad::PICTURE.y + (ty * TILE) as i32 * pad::SCALE,
                        TILE as u32 * pad::SCALE as u32,
                        TILE as u32 * pad::SCALE as u32,
                    );
                    self.screen.changed(r, now_ms);
                }
            }
        }
        std::mem::swap(&mut self.grey, &mut self.next);
    }

    /// Send the tiles that are due (a tile that keeps changing at the pace the panel can
    /// show it).
    pub fn flush(&mut self, cx: &mut Ctx, now_ms: u64) {
        let Show {
            screen,
            canvas,
            grey,
            hi,
            on_hi,
            ..
        } = self;
        let width = canvas.width as usize;
        // Only the quick mode is ever asked for: nothing is cleaned into greys.
        screen.show(cx, canvas, now_ms, |c, rect, _quality| {
            if *on_hi {
                paint_hi(&mut c.pixels, width, hi, rect);
                return;
            }
            let dots = |v: i32| (v / pad::SCALE) as usize;
            let area = (
                dots(rect.x - pad::PICTURE.x),
                dots(rect.y - pad::PICTURE.y),
                dots(rect.w as i32),
                dots(rect.h as i32),
            );
            pad::paint(&mut c.pixels, width, grey, area);
        });
    }

    /// Nothing waits to go to the panel.
    pub fn at_rest(&self) -> bool {
        self.screen.at_rest()
    }
}

/// The console's own screen `hi` into `rect` of the screen.
fn paint_hi(pixels: &mut [u8], width: usize, hi: &[u8], rect: Rect) {
    for y in rect.y..rect.bottom() {
        let sy = (y - pad::PICTURE.y) as usize;
        let sx = (rect.x - pad::PICTURE.x) as usize;
        let o = y as usize * width + rect.x as usize;
        pixels[o..o + rect.w as usize].copy_from_slice(&hi[sy * HI_W + sx..sy * HI_W + sx + rect.w as usize]);
    }
}

/// What is held, and when the game's next picture is due.
#[derive(Default)]
pub struct Pace {
    /// Fingers on the glass: their ids and the buttons under them.
    pub touches: Vec<(u32, u8)>,
    pub keys: u8,
    /// Pictures a tapped button stays down for yet.
    pub latch: [u8; 8],
    pub next: u64,
    pub clock_s: u64,
}

impl Pace {
    pub fn held(&self) -> u8 {
        self.touches.iter().fold(self.keys, |b, t| b | t.1)
    }

    /// Let go of everything: what is held now holds nothing until it moves or is pressed
    /// again (a finger that chose a game is still on A when it starts).
    pub fn release(&mut self) {
        self.touches.iter_mut().for_each(|t| t.1 = 0);
        self.keys = 0;
        self.latch = [0; 8];
    }

    /// Mark `bits` as only just pressed.
    pub fn press(&mut self, bits: u8) {
        for (i, l) in self.latch.iter_mut().enumerate() {
            if bits & 1 << i != 0 {
                *l = HOLD_FRAMES;
            }
        }
    }

    /// Run the pictures that are due at `now` (us), and look at the last of them when the
    /// picture is due.
    #[allow(clippy::too_many_arguments)]
    pub fn frames(&mut self, s: &mut Session, show: &mut Show, cx: &mut Ctx, set: &Settings, now: u64, sim: bool, unix0: i64) {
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
        if self.clock_s != now / 1_000_000 {
            self.clock_s = now / 1_000_000;
            s.gb.set_clock(unix0 + (now / 1_000_000) as i64);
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
        for i in 0..total {
            s.step(pressed(held, &self.latch), look && i + 1 == total);
            self.latch.iter_mut().for_each(|l| *l = l.saturating_sub(1));
        }
        if look {
            show.poke = false;
            show.due_ms = now_ms + SHOW_EVERY_MS;
            show.look(cx, now_ms, |b| s.gb.grey(b));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_lasts_and_opposites_cancel() {
        let mut latch = [0u8; 8];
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
        assert!(s.rewind[0].state.len() < 200_000, "{}", s.rewind[0].state.len());
        for _ in 0..REWIND_FRAMES as usize * (REWIND_KEEP + 5) {
            s.step(0, false);
        }
        assert_eq!(s.rewind.len(), REWIND_KEEP);
    }

    #[test]
    fn the_moment_and_the_slots_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let game = Game::practice();
        let mut s = Session::open(&game, dir.path(), 1000).unwrap();
        s.gb.set_buttons(button::RIGHT);
        for _ in 0..30 {
            s.gb.run_frame(true);
        }
        let there = s.shot();
        s.save_slot(1, 1500);
        s.gb.set_buttons(button::DOWN);
        for _ in 0..10 {
            s.gb.run_frame(true);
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
