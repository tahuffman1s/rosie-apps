//! Playing: the game with its saves, and the loop that runs it on the reader.
//!
//! The loop reads fingers and keys as they go down and come up (a button is held for as
//! long as the finger is on it, and two fingers hold two buttons), runs the game at its
//! real speed, and shows as many pictures as the panel can take. Only the part of the
//! picture that changed is sent, in the panel's quick two-tone mode; when the picture has
//! stood still for a moment that part is drawn again in clean greys.

use std::path::Path;
use std::time::{Duration, Instant};

use rosie_app::rosie_platform::{retry_busy, Event, Key, Refresh, TouchPhase, Waveform};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;

use crate::core::{button, GameBoy, H, W};
use crate::pad::{self, Hit};
use crate::shelf::{read_shot, write_atomic, Game, Meta, Picture, Saves, Settings};

/// One picture of the game, in microseconds (59.73 a second).
const FRAME_US: u64 = 16_743;
/// A touch shorter than this many pictures still counts as a press this long.
const HOLD_FRAMES: u8 = 3;
/// The picture has stood still this long: draw it in clean greys.
const STILL_US: u64 = 600_000;
/// Quick updates between two that clear the panel's shadows.
const FLASH_AFTER: u32 = 80;
/// With no button touched for this long the game is paused, to spare the battery.
const IDLE_US: u64 = 5 * 60 * 1_000_000;
const KEEP_EVERY_US: u64 = 60 * 1_000_000;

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
        })
    }

    /// The picture now, as greys.
    pub fn shot(&self) -> Vec<u8> {
        let mut out = vec![0; W * H];
        self.gb.grey(&mut out);
        out
    }

    fn keep_battery(&mut self) {
        if let Some(sav) = self.gb.changed_save() {
            write_atomic(&self.saves.battery(), &sav);
        }
    }

    /// Write everything down: the game can be closed, or the reader switched off.
    pub fn keep(&mut self, now: i64) {
        self.keep_battery();
        write_atomic(&self.saves.auto(), &self.gb.save_state());
        write_atomic(&self.saves.auto_shot(), &self.shot());
        self.meta.last_played = now;
        self.meta.seconds += self.played_us / 1_000_000;
        self.played_us %= 1_000_000;
        self.saves.set_meta(&self.meta);
    }

    pub fn save_slot(&mut self, n: usize, now: i64) {
        write_atomic(&self.saves.slot(n), &self.gb.save_state());
        write_atomic(&self.saves.slot_shot(n), &self.shot());
        self.meta.slots[n] = Some(now);
        self.saves.set_meta(&self.meta);
    }

    pub fn load_slot(&mut self, n: usize) -> Result<(), String> {
        let state =
            std::fs::read(self.saves.slot(n)).map_err(|_| "This slot is empty.".to_string())?;
        self.gb.load_state(&state).map_err(|e| e.text().to_string())
    }

    pub fn slot_shot(&self, n: usize) -> Option<Vec<u8>> {
        read_shot(&self.saves.slot_shot(n))
    }

    /// Switch the game off and on again. Its own save stays; the moment it was at is gone.
    pub fn restart(&mut self, now: i64) -> Result<(), String> {
        self.keep_battery();
        let mut gb = boot(&self.game, &self.saves)?;
        gb.set_clock(now);
        gb.run_frame(true);
        self.gb = gb;
        Ok(())
    }
}

/// Why the loop ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// The player asked for the menu (or the game paused itself).
    Menu,
    /// Home: save and close the app.
    Exit,
    /// The sim's script is used up: the screen stays as it is, for the screenshot.
    ScriptEnd,
}

type Area = (usize, usize, usize, usize);

fn union(a: Option<Area>, b: Area) -> Area {
    match a {
        None => b,
        Some(a) => {
            let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
            let (x1, y1) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
            (x0, y0, x1 - x0, y1 - y0)
        }
    }
}

/// The buttons the game sees: what is held, plus what was only just tapped. Opposite
/// directions never go down together (a real pad cannot, and games misbehave).
fn pressed(held: u8, latch: &[u8; 8]) -> u8 {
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
fn typed_button(code: u16) -> u8 {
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

struct Show {
    canvas: Canvas,
    /// The picture the panel shows, as greys.
    grey: Vec<u8>,
    /// The part of it shown in the quick mode, to be drawn cleanly when things stand still.
    rough: Option<Area>,
    quick_levels: u32,
    quick_wave: Waveform,
    /// The least time between two quick updates.
    gap_us: u64,
    last_us: u64,
    changed_us: u64,
    quick_count: u32,
}

impl Show {
    fn present(&self, cx: &mut Ctx, rect: Rect, waveform: Waveform, full: bool) {
        let _ = cx.platform_mut().display.present(
            &self.canvas.frame(),
            &[Refresh {
                rect,
                waveform,
                full,
            }],
        );
    }

    /// Paint the whole screen afresh, the picture in clean greys.
    fn everything(&mut self, cx: &mut Ctx, s: &Session, speed: u32, now: u64) {
        pad::draw_frame(cx.text_mut(), &mut self.canvas, &s.game.name, s.fast, speed);
        self.grey = s.shot();
        let vals: Vec<u16> = self
            .grey
            .iter()
            .map(|g| pad::steps(*g, pad::SIXTEEN_GREYS))
            .collect();
        let w = self.canvas.width as usize;
        pad::paint(
            &mut self.canvas.pixels,
            w,
            &vals,
            pad::SIXTEEN_GREYS,
            (0, 0, W, H),
        );
        let all = Rect::new(0, 0, self.canvas.width, self.canvas.height);
        self.present(cx, all, Waveform::Gc16, true);
        self.rough = None;
        self.quick_count = 0;
        self.last_us = now;
        self.changed_us = now;
    }

    /// May the panel be given another picture?
    fn ready(&self, cx: &mut Ctx, now: u64, sim: bool) -> bool {
        if sim {
            return true;
        }
        let since = now.saturating_sub(self.last_us);
        if since < self.gap_us {
            return false;
        }
        // Still drawing the last one? Then wait, but not for ever: a panel that never
        // reports itself free is drawn on anyway.
        let busy = matches!(cx.platform_mut().display.wait_idle(Duration::from_millis(1)), Err(e) if e.kind() == std::io::ErrorKind::TimedOut);
        !busy || since > 1_000_000
    }

    /// Show the game's new picture, if it differs and the panel is free.
    fn update(&mut self, cx: &mut Ctx, s: &Session, now: u64, sim: bool) {
        let grey = s.shot();
        let step = |g: &[u8], levels| {
            g.iter()
                .map(|v| pad::steps(*v, levels))
                .collect::<Vec<u16>>()
        };
        let w = self.canvas.width as usize;
        let old: Vec<u16> = self.grey.iter().map(|g| *g as u16).collect();
        let new: Vec<u16> = grey.iter().map(|g| *g as u16).collect();
        if let Some(area) = pad::changed(&old, &new) {
            self.changed_us = now;
            if self.ready(cx, now, sim) {
                let rect = pad::paint(
                    &mut self.canvas.pixels,
                    w,
                    &step(&grey, self.quick_levels),
                    self.quick_levels,
                    area,
                );
                self.present(cx, rect, self.quick_wave, false);
                self.grey = grey;
                self.rough = Some(union(self.rough, area));
                self.last_us = now;
                self.quick_count += 1;
            }
        } else if let Some(area) = self
            .rough
            .filter(|_| now.saturating_sub(self.changed_us) >= STILL_US)
        {
            if self.ready(cx, now, sim) {
                // Now and then the whole picture, with a flash that clears what the quick
                // updates left behind.
                let flash = self.quick_count >= FLASH_AFTER;
                let area = if flash { (0, 0, W, H) } else { area };
                let rect = pad::paint(
                    &mut self.canvas.pixels,
                    w,
                    &step(&grey, pad::SIXTEEN_GREYS),
                    pad::SIXTEEN_GREYS,
                    area,
                );
                self.present(
                    cx,
                    rect,
                    if flash {
                        Waveform::Gc16
                    } else {
                        Waveform::Gl16
                    },
                    flash,
                );
                self.rough = None;
                self.last_us = now;
                if flash {
                    self.quick_count = 0;
                }
            }
        }
    }
}

/// What is held, and when the game's next picture is due.
struct Pace {
    /// Fingers on the glass: their ids and the buttons under them.
    touches: Vec<(u32, u8)>,
    keys: u8,
    /// Pictures a tapped button stays down for yet.
    latch: [u8; 8],
    next: u64,
    clock_s: u64,
}

impl Pace {
    /// Run the pictures that are due at `now`, and show the last of them.
    #[allow(clippy::too_many_arguments)]
    fn frames(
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
        if self.clock_s != now / 1_000_000 {
            self.clock_s = now / 1_000_000;
            s.gb.set_clock(unix0 + (now / 1_000_000) as i64);
        }
        let total = n * if s.fast { set.speed as u64 } else { 1 };
        let draw = sim || now.saturating_sub(show.last_us) + FRAME_US >= show.gap_us;
        let held = self.touches.iter().fold(self.keys, |b, t| b | t.1);
        for i in 0..total {
            s.gb.set_buttons(pressed(held, &self.latch));
            s.gb.run_frame(draw && i + 1 == total);
            self.latch.iter_mut().for_each(|l| *l = l.saturating_sub(1));
        }
        if draw {
            show.update(cx, s, now, sim);
        }
    }
}

/// Run the game until the player leaves it. Everything is saved on the way out.
pub fn run(s: &mut Session, cx: &mut Ctx, set: &Settings) -> Leave {
    let sim = cx.platform_mut().name == "sim";
    let (sw, sh) = cx.size();
    let unix0 = cx.platform_mut().clock.unix();
    let started = Instant::now();
    let mut sim_us: Option<u64> = None;
    let mut sim_base = 0;
    let fast_ok = cx.platform_mut().display.caps().fast;
    let (quick_levels, quick_wave, gap_us) = match set.picture {
        Picture::Fast => (
            pad::BLACK_WHITE,
            if fast_ok {
                Waveform::Fast
            } else {
                Waveform::A2
            },
            90_000,
        ),
        Picture::Greys => (pad::FOUR_GREYS, Waveform::Du4, 220_000),
    };
    let mut show = Show {
        canvas: Canvas::new(sw, sh),
        grey: Vec::new(),
        rough: None,
        quick_levels,
        quick_wave,
        gap_us,
        last_us: 0,
        changed_us: 0,
        quick_count: 0,
    };
    s.note = None;
    show.everything(cx, s, set.speed, 0);

    let mut pace = Pace {
        touches: Vec::new(),
        keys: 0,
        latch: [0; 8],
        next: 0,
        clock_s: u64::MAX,
    };
    let mut last_input = 0u64;
    let mut last_keep = 0u64;
    let mut last_battery = 0u64;

    let leave = loop {
        let now = if sim {
            sim_us.map_or(0, |t| t - sim_base)
        } else {
            started.elapsed().as_micros() as u64
        };
        let wait = Duration::from_micros(pace.next.saturating_sub(now).min(FRAME_US));
        let events = cx.platform_mut().input.poll(Some(wait)).unwrap_or_default();
        if sim && events.is_empty() {
            break Leave::ScriptEnd;
        }
        let mut leave = None;
        let mut sleep = false;
        for ev in events {
            if sim {
                let t = ev.time_ms() * 1000;
                if sim_us.is_none() {
                    sim_base = t;
                }
                sim_us = Some(t.max(sim_us.unwrap_or(0)));
                // The script's time jumps from event to event: the game runs through the
                // time up to this one with the buttons as they were.
                pace.frames(
                    s,
                    &mut show,
                    cx,
                    set,
                    sim_us.unwrap_or(0) - sim_base,
                    sim,
                    unix0,
                );
            }
            let (touches, keys, latch) = (&mut pace.touches, &mut pace.keys, &mut pace.latch);
            let press = |bits: u8, latch: &mut [u8; 8]| {
                for (i, l) in latch.iter_mut().enumerate() {
                    if bits & 1 << i != 0 {
                        *l = HOLD_FRAMES;
                    }
                }
            };
            match ev {
                // A wait in a sim script: only time passes.
                Event::Touch { id: u32::MAX, .. } => continue,
                Event::Touch {
                    id,
                    phase: TouchPhase::Down,
                    x,
                    y,
                    ..
                } => match pad::hit(x, y) {
                    Hit::Menu => leave = Some(Leave::Menu),
                    Hit::Fast => {
                        s.fast = !s.fast;
                        let r = pad::draw_fast(cx.text_mut(), &mut show.canvas, s.fast, set.speed);
                        show.present(cx, r, Waveform::Gl16, false);
                    }
                    Hit::Buttons(b) => {
                        touches.retain(|t| t.0 != id);
                        touches.push((id, b));
                        press(b, latch);
                    }
                },
                Event::Touch {
                    id,
                    phase: TouchPhase::Move,
                    x,
                    y,
                    ..
                } => {
                    // A finger sliding from one button to another, as a thumb does on a pad.
                    if let (Some(t), Hit::Buttons(b)) =
                        (touches.iter_mut().find(|t| t.0 == id), pad::hit(x, y))
                    {
                        press(b & !t.1, latch);
                        t.1 = b;
                    }
                }
                Event::Touch {
                    id,
                    phase: TouchPhase::Up,
                    ..
                } => touches.retain(|t| t.0 != id),
                Event::Key { key, down, .. } => match key {
                    Key::PageForward | Key::PageBack | Key::Enter => {
                        let bit = match key {
                            Key::PageBack => button::B,
                            Key::Enter => button::START,
                            _ => button::A,
                        };
                        if !set.page_keys && key != Key::Enter {
                        } else if down {
                            *keys |= bit;
                            press(bit, latch);
                        } else {
                            *keys &= !bit;
                        }
                    }
                    Key::Menu | Key::Back if down => leave = Some(Leave::Menu),
                    Key::Home if down => leave = Some(Leave::Exit),
                    Key::Power if down => sleep = true,
                    _ => {}
                },
                Event::Typed {
                    code, down, repeat, ..
                } => {
                    let bit = typed_button(code);
                    if repeat {
                    } else if bit != 0 && down {
                        *keys |= bit;
                        press(bit, latch);
                    } else if bit != 0 {
                        *keys &= !bit;
                    } else if down && code == 1 {
                        leave = Some(Leave::Menu);
                    } else if down && code == 15 {
                        s.fast = !s.fast;
                        let r = pad::draw_fast(cx.text_mut(), &mut show.canvas, s.fast, set.speed);
                        show.present(cx, r, Waveform::Gl16, false);
                    }
                }
                _ => continue,
            }
            last_input = now;
        }
        let now = if sim {
            sim_us.map_or(0, |t| t - sim_base)
        } else {
            started.elapsed().as_micros() as u64
        };
        let unix = unix0 + (now / 1_000_000) as i64;
        if let Some(l) = leave {
            s.played_us += now;
            break l;
        }
        if sleep {
            // The power key: write everything down, sleep, and go on where it was.
            s.keep(unix);
            let _ = cx.platform_mut().display.wait_idle(Duration::from_secs(2));
            if let Some(p) = cx.platform_mut().power.as_mut() {
                let _ = retry_busy(5, Duration::from_millis(300), || p.suspend());
            }
            if !sim {
                let _ = cx
                    .platform_mut()
                    .input
                    .poll(Some(Duration::from_millis(50)));
            }
            pace.touches.clear();
            pace.keys = 0;
            let now = if sim {
                now
            } else {
                started.elapsed().as_micros() as u64
            };
            show.everything(cx, s, set.speed, now);
            pace.next = now;
            last_input = now;
            continue;
        }
        if !sim && now.saturating_sub(last_input) > IDLE_US {
            s.note =
                Some("Paused after five minutes without a button, to spare the battery.".into());
            s.played_us += last_input;
            break Leave::Menu;
        }

        pace.frames(s, &mut show, cx, set, now, sim, unix0);
        if now.saturating_sub(last_battery) >= 2_000_000 {
            last_battery = now;
            s.keep_battery();
        }
        if !sim && now.saturating_sub(last_keep) >= KEEP_EVERY_US {
            last_keep = now;
            s.keep(unix);
        }
    };
    let now = if sim {
        sim_us.map_or(0, |t| t - sim_base)
    } else {
        started.elapsed().as_micros() as u64
    };
    if leave == Leave::ScriptEnd {
        s.played_us += now;
        // The picture of the sim is taken from the app's own canvas: give it ours.
        let px = show.canvas.pixels.clone();
        let _ = cx.draw_raw_as(rosie_app::rosie_ui::refresh::Change::Screen, |c| {
            c.pixels.copy_from_slice(&px)
        });
    }
    s.keep(unix0 + (now / 1_000_000) as i64);
    leave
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
