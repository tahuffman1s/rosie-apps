//! The app's loop: the list of games, then the game until it ends.
//!
//! While a game plays, the app looks at the engine's picture every [`LOOK_MS`] (at once
//! after a button), runs the game tics that are due in between, and sends the tiles of the
//! picture that changed when Tusche's presenter says so ([`PACE`]). The engine runs its game at its own
//! speed, 35 tics a second, whatever the panel shows.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rosie_app::rosie_platform::{Event, Key, Refresh, TouchPhase, Waveform, WifiState};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;

use crate::dots::{self, Dots, Light, COLS, PTILE, ROWS};
use crate::engine::{self, key};
use crate::pad::{self, Btn, PICTURE, SH, SW};
use crate::text;
use crate::wads::{self, Wad};
use tusche::present::{BySpeed, Flush, Foresee, Options, Presenter, Rest};
use tusche::{Leave, Mode, Pace, Panel};

/// `INKFIEND_TRACE`: what goes to the panel, and the input, on stderr (for tuning).
fn trace() -> bool {
    std::env::var_os("INKFIEND_TRACE").is_some()
}

/// How often the picture is looked at while nothing is pressed (ms).
pub const LOOK_MS: u64 = 40;

pub enum End {
    Exit,
    /// The sim's script was used up.
    ScriptEnd,
}

thread_local! {
    /// The app's context while the engine runs, for when the engine stops by itself (an
    /// error, or Quit in its menu) from inside a call.
    static CX: Cell<*mut Ctx> = const { Cell::new(std::ptr::null_mut()) };
}

struct Settings {
    light: Light,
    last: Option<PathBuf>,
    /// How the picture is sent: see [`Motion`].
    motion: Motion,
    /// Blue noise in the place of the ordered pattern.
    blue: bool,
    /// The panel's four quick greys in the place of black and white.
    four: bool,
    /// A picture that stands still is shown once more in greys.
    clean: bool,
}

/// How the picture is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    /// A tile again when the panel has shown it whole, looked at 25 times a second: as
    /// it has always been.
    Steady,
    /// Looked at 60 times a second; a tile at once where the dots it turns have arrived,
    /// held where they are still on their way.
    BySpeed,
    /// Looked at 60 times a second, every tile at once: dots are turned round on their
    /// way.
    Quick,
}

impl Motion {
    const ALL: [Motion; 3] = [Motion::Steady, Motion::BySpeed, Motion::Quick];
    fn name(self) -> &'static str {
        ["STEADY", "BY SPEED", "QUICK"][self as usize]
    }
    /// How often the picture is looked at (ms).
    fn look_ms(self) -> u64 {
        if self == Motion::Steady {
            LOOK_MS
        } else {
            16
        }
    }
}

impl Settings {
    fn path(cx: &Ctx) -> PathBuf {
        cx.env().data.join("settings.txt")
    }
    fn load(cx: &Ctx) -> Settings {
        let mut s = Settings {
            light: Light::Brighter,
            last: None,
            motion: Motion::Quick,
            blue: false,
            four: false,
            clean: false,
        };
        // Settings kept from before the quick way became the one it comes with: taken to
        // it once, and what is chosen after that is kept.
        let mut tuned = false;
        for line in std::fs::read_to_string(Self::path(cx))
            .unwrap_or_default()
            .lines()
        {
            match line.split_once('=') {
                Some(("light", v)) => s.light = Light::from_index(v.trim().parse().unwrap_or(2)),
                Some(("last", v)) => s.last = Some(PathBuf::from(v.trim())),
                Some(("motion", v)) => {
                    s.motion = Motion::ALL[v.trim().parse::<usize>().unwrap_or(0).min(2)]
                }
                Some(("blue", v)) => s.blue = v.trim() == "1",
                Some(("four", v)) => s.four = v.trim() == "1",
                Some(("clean", v)) => s.clean = v.trim() == "1",
                Some(("tuned", _)) => tuned = true,
                _ => {}
            }
        }
        if !tuned {
            s.motion = Motion::Quick;
        }
        s
    }
    fn save(&self, cx: &Ctx) {
        let mut t = format!(
            "light={}\nmotion={}\nblue={}\nfour={}\nclean={}\ntuned=1\n",
            self.light.index(),
            self.motion as usize,
            self.blue as u8,
            self.four as u8,
            self.clean as u8
        );
        if let Some(l) = &self.last {
            t += &format!("last={}\n", l.display());
        }
        let _ = std::fs::create_dir_all(&cx.env().data);
        let _ = std::fs::write(Self::path(cx), t);
    }
}

fn present(cx: &mut Ctx, c: &Canvas, list: &[Refresh]) -> bool {
    cx.platform_mut().display.present(&c.frame(), list).is_ok()
}

fn whole(cx: &mut Ctx, c: &Canvas, waveform: Waveform) {
    let _ = present(
        cx,
        c,
        &[Refresh {
            rect: Rect::new(0, 0, SW as u32, SH as u32),
            waveform,
            full: false,
        }],
    );
}

pub fn run(cx: &mut Ctx) -> End {
    let sim = cx.platform_mut().name == "sim";
    if sim {
        engine::use_virtual_clock(0);
    }
    let mut settings = Settings::load(cx);
    let mut c = Canvas::new(SW as u32, SH as u32);
    let (wad, addon) = match pick(cx, &mut c, &mut settings, sim) {
        Ok(w) => w,
        Err(end) => return end,
    };
    settings.last = Some(addon.clone().unwrap_or_else(|| wad.path.clone()));
    settings.save(cx);
    play(cx, &mut c, &mut settings, &wad, addon.as_deref(), sim)
}

/// Wait for input; in the sim, the script's events with its clock moved on.
fn poll(cx: &mut Ctx, wait_ms: u64, sim: bool) -> Option<Vec<Event>> {
    let events = poll_raw(cx, wait_ms, sim)?;
    if sim {
        engine::advance_to(sim_time(&events));
    }
    Some(events)
}

/// Wait for input; `None` when the sim's script is used up. The sim's clock is left as it
/// was: the caller runs the time up to the events first.
fn poll_raw(cx: &mut Ctx, wait_ms: u64, sim: bool) -> Option<Vec<Event>> {
    let events = cx
        .platform_mut()
        .input
        .poll(Some(Duration::from_millis(wait_ms.max(1))))
        .unwrap_or_default();
    (!(sim && events.is_empty())).then_some(events)
}

/// The time of the sim's events (ms).
fn sim_time(events: &[Event]) -> u64 {
    events.iter().map(|e| e.time_ms()).max().unwrap_or(0)
}

// The list of games.

struct Row {
    rect: Rect,
    act: Act,
}

#[derive(Clone, Debug)]
enum Act {
    Play(usize),
    Picture,
    Freedoom,
    Prev,
    Next,
    Close,
}

const PER_PAGE: usize = 7;

fn roots(cx: &Ctx) -> Vec<PathBuf> {
    vec![cx.env().data.join("wads"), cx.env().books.clone()]
}

fn draw_list(c: &mut Canvas, list: &[Wad], page: usize, note: &str) -> Vec<Row> {
    c.fill(PAPER);
    let mut rows = Vec::new();
    text::line(c, "INKFIEND", 40, 80, 10, INK);
    text::line(c, "THE DOOM ENGINE, IN DOTS", 44, 170, 3, INK);
    c.fill_rect(Rect::new(40, 210, (SW - 80) as u32, 6), INK);
    let r = Rect::new(SW - 260, 84, 220, 80);
    button(c, r, "PICTURE");
    rows.push(Row {
        rect: r,
        act: Act::Picture,
    });
    let mut y = 250;
    if list.is_empty() {
        let msg = "No game files yet. Copy WAD files into the books folder from a computer (any folder, up to five deep), or get Freedoom: a free game made for this engine, with its own maps and pictures.";
        for l in text::wrap(msg, 30) {
            text::line(c, &l, 44, y, 4, INK);
            y += 48;
        }
    }
    let pages = list.len().div_ceil(PER_PAGE).max(1);
    let page = page.min(pages - 1);
    for (i, w) in list.iter().enumerate().skip(page * PER_PAGE).take(PER_PAGE) {
        let r = Rect::new(40, y, (SW - 80) as u32, 100);
        c.fill_rect(r, INK);
        c.fill_rect(Rect::new(r.x + 6, r.y + 6, r.w - 12, r.h - 12), PAPER);
        let name: String = w.name.chars().take(20).collect();
        text::line(c, &name, r.x + 28, r.y + 22, 5, INK);
        text::line(
            c,
            if w.iwad { "WHOLE GAME" } else { "ADD-ON" },
            r.x + 28,
            r.y + 70,
            2,
            INK,
        );
        text::line(c, "\u{25b6}", r.right() - 70, r.y + 32, 5, INK);
        rows.push(Row {
            rect: r,
            act: Act::Play(i),
        });
        y += 116;
    }
    if pages > 1 {
        let (pr, nx) = (Rect::new(40, y, 180, 80), Rect::new(SW - 220, y, 180, 80));
        for (r, l, a) in [
            (pr, "\u{25c0} BACK", Act::Prev),
            (nx, "MORE \u{25b6}", Act::Next),
        ] {
            button(c, r, l);
            rows.push(Row { rect: r, act: a });
        }
        text::mid(
            c,
            &format!("{} / {}", page + 1, pages),
            Rect::new(220, y, (SW - 440) as u32, 80),
            3,
            INK,
        );
    }
    let bottom = SH - 140;
    if !list.iter().any(|w| w.name.starts_with("FREEDOOM")) {
        let r = Rect::new(40, bottom, 440, 96);
        button(c, r, "GET FREEDOOM");
        rows.push(Row {
            rect: r,
            act: Act::Freedoom,
        });
    }
    let r = Rect::new(SW - 260, bottom, 220, 96);
    button(c, r, "CLOSE");
    rows.push(Row {
        rect: r,
        act: Act::Close,
    });
    let mut ny = bottom - 30 - 36 * text::wrap(note, 34).len() as i32;
    for l in text::wrap(note, 34) {
        text::line(c, &l, 44, ny, 3, INK);
        ny += 36;
    }
    rows
}

fn button(c: &mut Canvas, r: Rect, label: &str) {
    c.fill_rect(r, INK);
    c.fill_rect(Rect::new(r.x + 5, r.y + 5, r.w - 10, r.h - 10), PAPER);
    text::mid(c, label, r, 4, INK);
}

/// The game chosen, and the add-on to play on it.
fn pick(
    cx: &mut Ctx,
    c: &mut Canvas,
    settings: &mut Settings,
    sim: bool,
) -> Result<(Wad, Option<PathBuf>), End> {
    let mut list = wads::find(&roots(cx));
    let mut page = settings
        .last
        .as_ref()
        .and_then(|l| list.iter().position(|w| &w.path == l))
        .map_or(0, |i| i / PER_PAGE);
    let mut note = String::new();
    let mut rows = draw_list(c, &list, page, &note);
    // (The runtime cleared the screen as the app opened.)
    whole(cx, c, Waveform::Gl16);
    loop {
        let Some(events) = poll(cx, 60_000, sim) else {
            return Err(End::ScriptEnd);
        };
        let mut act = None;
        for e in events {
            match e {
                Event::Touch {
                    phase: TouchPhase::Down,
                    x,
                    y,
                    ..
                } => {
                    act = rows
                        .iter()
                        .find(|r| r.rect.contains(x, y))
                        .map(|r| r.act.clone())
                        .or(act);
                }
                Event::Key {
                    key: Key::Home,
                    down: true,
                    ..
                } => return Err(End::Exit),
                Event::Key {
                    key: Key::Power,
                    down: true,
                    ..
                } => sleep(cx),
                Event::Key {
                    key: Key::Enter,
                    down: true,
                    ..
                } if !list.is_empty() => act = Some(Act::Play(page * PER_PAGE)),
                Event::Key {
                    key: Key::PageForward,
                    down: true,
                    ..
                } => act = Some(Act::Next),
                Event::Key {
                    key: Key::PageBack,
                    down: true,
                    ..
                } => act = Some(Act::Prev),
                _ => {}
            }
        }
        match act {
            None => continue,
            Some(Act::Close) => return Err(End::Exit),
            Some(Act::Picture) => {
                if let Some(end) = picture(cx, c, settings, sim) {
                    return Err(end);
                }
            }
            Some(Act::Play(i)) => {
                let w = &list[i];
                if w.iwad {
                    return Ok((w.clone(), None));
                }
                // An add-on plays on a whole game: the one played last, else the first.
                let base = list
                    .iter()
                    .filter(|x| x.iwad)
                    .find(|x| Some(&x.path) == settings.last.as_ref())
                    .or_else(|| list.iter().find(|x| x.iwad));
                match base {
                    Some(b) => return Ok((b.clone(), Some(w.path.clone()))),
                    None => note =
                        "An add-on needs a whole game to play on: copy one too, or get Freedoom."
                            .into(),
                }
            }
            Some(Act::Prev) => page = page.saturating_sub(1),
            Some(Act::Next) => page = (page + 1).min(list.len().div_ceil(PER_PAGE).max(1) - 1),
            Some(Act::Freedoom) => {
                note = match fetch(cx, c, sim) {
                    Ok(()) => "Freedoom is here: Freedoom 1 has episodes, Freedoom 2 one long run of maps.".into(),
                    Err(e) => e,
                };
                list = wads::find(&roots(cx));
            }
        }
        rows = draw_list(c, &list, page, &note);
        whole(cx, c, Waveform::Gl16);
    }
}

/// The picture's settings: each row is tapped to change it. Everything is as it has
/// always been until one is changed.
fn picture(cx: &mut Ctx, c: &mut Canvas, settings: &mut Settings, sim: bool) -> Option<End> {
    loop {
        c.fill(PAPER);
        text::line(c, "THE PICTURE", 40, 80, 7, INK);
        c.fill_rect(Rect::new(40, 160, (SW - 80) as u32, 6), INK);
        let rows = [
            ("MOTION", settings.motion.name(), match settings.motion {
                Motion::Steady => "A tile again when the panel has shown it whole. As it has always been.",
                Motion::BySpeed => "Looked at 60 times a second: at once where it moves gently, whole pictures where it moves fast.",
                Motion::Quick => "Looked at 60 times a second, everything at once. Closest to the game; fast movement is a blur.",
            }),
            ("DOTS", if settings.blue { "BLUE NOISE" } else { "ORDERED" }, if settings.blue { "Greys without the grid of rows and columns." } else { "Greys as a 4 by 4 pattern. As it has always been." }),
            ("GREYS", if settings.four { "FOUR" } else { "TWO" }, if settings.four { "The panel's quick mode of four greys: smoother, if the panel keeps up." } else { "Black and white dots. As it has always been." }),
            ("AT REST", if settings.clean { "CLEANED" } else { "AS IT IS" }, if settings.clean { "A picture that stands still is shown once more, which takes shadows away." } else { "A picture that stands still is left alone. As it has always been." }),
        ];
        let mut hits = Vec::new();
        for (k, (name, value, note)) in rows.iter().enumerate() {
            let r = Rect::new(40, 200 + k as i32 * 190, (SW - 80) as u32, 100);
            c.fill_rect(r, INK);
            c.fill_rect(Rect::new(r.x + 6, r.y + 6, r.w - 12, r.h - 12), PAPER);
            text::line(c, name, r.x + 28, r.y + 34, 5, INK);
            text::line(
                c,
                value,
                r.right() - 28 - text::width(value, 5),
                r.y + 34,
                5,
                INK,
            );
            for (j, l) in text::wrap(note, 60).iter().take(2).enumerate() {
                text::line(c, l, r.x + 8, r.bottom() + 12 + j as i32 * 26, 2, INK);
            }
            hits.push(r);
        }
        let done = Rect::new(SW - 260, SH - 140, 220, 96);
        button(c, done, "DONE");
        whole(cx, c, Waveform::Gl16);
        let tapped = loop {
            let events = match poll(cx, 60_000, sim) {
                Some(e) => e,
                None => return Some(End::ScriptEnd),
            };
            let mut tapped = None;
            for e in events {
                match e {
                    Event::Touch {
                        phase: TouchPhase::Down,
                        x,
                        y,
                        ..
                    } => {
                        if done.contains(x, y) {
                            settings.save(cx);
                            return None;
                        }
                        tapped = hits.iter().position(|r| r.contains(x, y)).or(tapped);
                    }
                    Event::Key {
                        key: Key::Home,
                        down: true,
                        ..
                    } => {
                        settings.save(cx);
                        return None;
                    }
                    Event::Key {
                        key: Key::Power,
                        down: true,
                        ..
                    } => sleep(cx),
                    _ => {}
                }
            }
            if let Some(k) = tapped {
                break k;
            }
        };
        match tapped {
            0 => settings.motion = Motion::ALL[(settings.motion as usize + 1) % 3],
            1 => settings.blue = !settings.blue,
            2 => settings.four = !settings.four,
            _ => settings.clean = !settings.clean,
        }
    }
}

fn message(cx: &mut Ctx, c: &mut Canvas, title: &str, body: &str, waveform: Waveform) {
    c.fill(PAPER);
    text::line(c, title, 40, 120, 6, INK);
    let mut y = 220;
    for l in text::wrap(body, 30) {
        text::line(c, &l, 44, y, 4, INK);
        y += 48;
    }
    whole(cx, c, waveform);
}

fn fetch(cx: &mut Ctx, c: &mut Canvas, sim: bool) -> Result<(), String> {
    if sim {
        return Err("No network in the sim.".into());
    }
    // Wi-Fi on and connected, waiting up to 30 seconds for it.
    match cx.platform_mut().wifi.as_mut() {
        None => return Err("This reader has no Wi-Fi.".into()),
        Some(w) if !w.enabled() => {
            if w.set_enabled(true).is_err() {
                return Err("Wi-Fi could not be turned on.".into());
            }
        }
        _ => {}
    }
    message(cx, c, "FREEDOOM", "Waiting for Wi-Fi...", Waveform::Gl16);
    let mut connected = false;
    for _ in 0..60 {
        if let Some(w) = cx.platform_mut().wifi.as_mut() {
            if w.status().is_ok_and(|s| s.state == WifiState::Connected) {
                connected = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if !connected {
        return Err(
            "Wi-Fi did not connect. Choose a network in Rosie's settings and try again.".into(),
        );
    }
    let dir = cx.env().data.join("wads");
    let mb = |b: u64| b / 1_000_000;
    let mut shown = u64::MAX;
    let total = mb(wads::FREEDOOM_BYTES);
    let r = wads::get_freedoom(&dir, |got| {
        if mb(got) / 2 != shown {
            shown = mb(got) / 2;
            message(
                cx,
                c,
                "FREEDOOM",
                &format!(
                    "Fetching Freedoom (BSD licence) from GitHub: {} of {} MB.",
                    mb(got),
                    total
                ),
                Waveform::Du,
            );
        }
    });
    let _ = cx.platform_mut().display.wait_idle(Duration::from_secs(1));
    r
}

fn sleep(cx: &mut Ctx) {
    engine::hold(true);
    let _ = cx.platform_mut().display.wait_idle(Duration::from_secs(2));
    if let Some(p) = cx.platform_mut().power.as_mut() {
        for _ in 0..5 {
            if p.suspend().is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    engine::hold(false);
}

// The game.

/// The engine stopped by itself: Quit chosen in its menu (`None`), or an error.
fn stopped(msg: Option<&str>) {
    let p = CX.with(|c| c.get());
    if p.is_null() {
        return;
    }
    // SAFETY: set by `play` to its `&mut Ctx` for as long as the engine can call back,
    // on this thread; the frame holding that borrow is suspended inside the engine's call
    // and never resumes (the process exits after this).
    let cx = unsafe { &mut *p };
    if let Some(msg) = msg {
        let sim = cx.platform_mut().name == "sim";
        cx.platform_mut().display.game_mode(false);
        let mut c = Canvas::new(SW as u32, SH as u32);
        message(
            cx,
            &mut c,
            "THE GAME STOPPED",
            &format!("{msg}\n\nTap the screen to close."),
            Waveform::Gc16,
        );
        while let Some(events) = poll(cx, 60_000, sim) {
            if events.iter().any(|e| {
                matches!(
                    e,
                    Event::Touch {
                        phase: TouchPhase::Down,
                        ..
                    } | Event::Key { down: true, .. }
                )
            }) {
                break;
            }
        }
    }
    let _ = cx.platform_mut().display.wait_idle(Duration::from_secs(2));
    cx.platform_mut().display.game_mode(false);
}

/// A key of a USB keyboard (evdev code) as the engine's key.
pub fn typed_key(code: u16, ch: Option<char>) -> Option<u8> {
    Some(match code {
        1 => key::ESCAPE,
        14 => key::BACKSPACE,
        15 => key::TAB,
        28 | 96 => key::ENTER,
        29 | 97 => key::RCTRL,
        42 | 54 => key::RSHIFT,
        56 | 100 => key::RALT,
        57 => b' ',
        59..=68 => key::F1 + (code - 59) as u8,
        87 => key::F11,
        88 => key::F12,
        103 => key::UP,
        108 => key::DOWN,
        105 => key::LEFT,
        106 => key::RIGHT,
        119 => key::PAUSE,
        _ => match ch {
            Some(c) if c.is_ascii_graphic() => c.to_ascii_lowercase() as u8,
            _ => return None,
        },
    })
}

/// How the picture goes to the panel.
///
/// - **A small change goes out at once.** A tile that stood still (the status bar's face,
///   a number, a door opening ahead) is sent the moment it changes; one that keeps
///   changing is sent again only when the panel has shown it whole (0.12 s, what the
///   quick mode takes). Changed tiles that touch go out together, when all of them are
///   ready: a thing that moves is never shown half here and half there.
/// - **A new view goes out whole.** Turning or walking changes most of the picture at
///   every look. Sent tile by tile as each is ready, the panel showed a patchwork of two
///   views. Instead a big change (30 % of the tiles) waits until every tile in it is
///   ready and goes out as one picture: about eight pictures a second while the player
///   moves.
/// - **Never more than the panel takes.** The driver holds 64 updates; at most 32 are
///   counted in flight. When the panel says it is full, nothing goes out for a moment,
///   longer each time it is full again, and then all that waited goes as one picture.
const PACE: Pace = Pace {
    gap_ms: 120,
    big_percent: 30,
    settle_ms: None,
    max_in_flight: 32,
    flight_ms: 300,
    backoff_ms: 80,
    backoff_most_ms: 640,
    max_rects: 6,
    leave: Leave::First,
};

/// Where the picture is on the screen.
const AT: (usize, usize) = (PICTURE.x as usize, PICTURE.y as usize);

/// The display, noting whether what it was last given left a full redraw's greys.
struct Traced<'a> {
    display: tusche_rosie::Display<'a>,
    leave: bool,
}

impl Panel for Traced<'_> {
    fn present(
        &mut self,
        frame: &tusche::Frame,
        updates: &[tusche::Update],
    ) -> Result<(), tusche::Full> {
        self.leave = updates.iter().any(|u| u.mode == Mode::Mono);
        self.display.present(frame, updates)
    }

    fn supports(&self, mode: Mode) -> bool {
        self.display.supports(mode)
    }
}

struct Play {
    dots: Dots,
    /// Which tiles go out when, what the panel has, and what it refused (Tusche).
    show: Presenter,
    changed: Vec<usize>,
    quick: Waveform,
}

impl Play {
    fn new(quick: Waveform, settings: &Settings) -> Play {
        let picture = tusche::Rect::new(PICTURE.x, PICTURE.y, PICTURE.w, PICTURE.h);
        // Looked at 60 times a second, a tile may go at every look, and an update is
        // counted in flight for little more than the panel takes.
        let fast = Pace {
            gap_ms: 14,
            flight_ms: 150,
            max_in_flight: 48,
            max_rects: 5,
            leave: Leave::Together,
            ..PACE
        };
        let pace = if settings.motion == Motion::Steady {
            PACE
        } else {
            fast
        };
        let opts = Options {
            by_speed: (settings.motion == Motion::BySpeed).then_some(BySpeed {
                dot_ms: 120,
                turn_percent: 0,
            }),
            // Cleaned only where a shadow would be seen (Tusche's count of what the quick
            // modes have left).
            rest: settings.clean.then(|| Rest { foresee: Some(Foresee::default()), ..Rest::default() }),
            quick: if settings.four {
                Mode::Quick4
            } else {
                Mode::Quick
            },
            ..Options::default()
        };
        let mut dots = Dots::default();
        if settings.blue {
            dots.set_blue(true);
        }
        if settings.four {
            dots.set_four_greys(true);
        }
        Play {
            dots,
            show: Presenter::new(picture, PTILE as u32, pace, opts),
            changed: Vec::new(),
            quick,
        }
    }

    /// The whole picture into the canvas.
    fn blit_all(&mut self, c: &mut Canvas) {
        self.dots.draw_all();
        let w = c.width as usize;
        for i in 0..COLS * ROWS {
            self.dots.blit(i, &mut c.pixels, w, AT);
        }
        self.show.redrawn(&tusche::Frame {
            pixels: &c.pixels,
            width: w,
            height: c.height as usize,
        });
    }

    /// Run the game to now and look at its picture.
    fn look(&mut self) {
        if engine::tick() {
            let f = engine::frame();
            if !f.is_empty() {
                self.dots.look(f, &mut self.changed);
                for &i in &self.changed {
                    self.show.mark(i);
                }
            }
        }
    }

    /// Send what is due: the tiles are drawn as dots now, and only those in which a dot
    /// turned go out.
    fn flush(&mut self, cx: &mut Ctx, c: &mut Canvas, now: u64) {
        let w = c.width as usize;
        let dots = &mut self.dots;
        let mut panel = Traced {
            display: tusche_rosie::Display::new(cx, self.quick),
            leave: false,
        };
        let done = self
            .show
            .flush(now, &mut panel, &mut c.pixels, w, |i, _, _, pixels| {
                dots.draw(i);
                dots.blit(i, pixels, w, AT);
            });
        if let (true, Flush::Sent { tiles, updates }) = (trace(), done) {
            eprintln!(
                "t={now} tiles={tiles} rects={updates} leave={}",
                panel.leave
            );
        }
    }
}

/// What is held: fingers on the buttons, device keys, and Run while it is on.
#[derive(Default)]
struct Held {
    touches: Vec<(u32, u32)>,
    keys: u32,
    run: bool,
    /// The buttons whose keys the engine has down, and which key each sent.
    sent: Vec<(Btn, u8)>,
}

impl Held {
    fn bits(&self) -> u32 {
        self.touches.iter().fold(self.keys, |a, t| a | t.1)
            | if self.run { Btn::Run.bit() } else { 0 }
    }

    /// Tell the engine what changed.
    fn send(&mut self) {
        let bits = self.bits();
        let menu = engine::in_menu();
        for b in pad::ALL {
            let down = bits & b.bit() != 0;
            let at = self.sent.iter().position(|(x, _)| *x == b);
            match (down, at) {
                (true, None) => {
                    if let Some(k) = b.key(menu) {
                        engine::press(k, true);
                        self.sent.push((b, k));
                    }
                }
                (false, Some(i)) => {
                    let (_, k) = self.sent.swap_remove(i);
                    engine::press(k, false);
                }
                _ => {}
            }
        }
    }
}

fn play(
    cx: &mut Ctx,
    c: &mut Canvas,
    settings: &mut Settings,
    wad: &Wad,
    addon: Option<&Path>,
    sim: bool,
) -> End {
    // The game's own files (its settings and saves) in a folder of its own.
    let name = match addon {
        Some(a) => format!(
            "{}+{}",
            wad.name,
            a.file_stem()
                .map(|s| s.to_string_lossy().to_ascii_uppercase())
                .unwrap_or_default()
        ),
        None => wad.name.clone(),
    };
    let dir = cx
        .env()
        .data
        .join("games")
        .join(name.replace(['/', '\\'], "_"));
    let _ = std::fs::create_dir_all(&dir);

    let quick = if cx.platform_mut().display.caps().fast {
        Waveform::Fast
    } else {
        Waveform::A2
    };
    let mut p = Play::new(quick, settings);
    let look_ms = settings.motion.look_ms();
    let mut held = Held::default();
    let mut drawn = (0u32, false);

    c.fill(PAPER);
    pad::draw_frame(c, &format!("INKFIEND \u{b7} {name}"));
    pad::draw_all(c, 0, false);
    c.fill_rect(PICTURE, INK);
    message_in_picture(c, "STARTING...");
    whole(cx, c, Waveform::Gc16);

    let mut args = vec!["-iwad".to_string(), wad.path.display().to_string()];
    if let Some(a) = addon {
        args.push("-file".into());
        args.push(a.display().to_string());
    }
    CX.with(|x| x.set(cx as *mut Ctx));
    engine::start(&args, &dir, Box::new(stopped));
    cx.platform_mut().display.game_mode(true);
    let set_light = |p: &mut Play, light: Light| {
        if let Some(pal) = engine::palette() {
            p.dots.set_greys(dots::greys(&pal, light));
        }
    };
    set_light(&mut p, settings.light);
    p.look();
    p.blit_all(c);
    let _ = present(
        cx,
        c,
        &[Refresh {
            rect: PICTURE,
            waveform: Waveform::Gl16,
            full: false,
        }],
    );

    let mut next_look = engine::now_ms() + look_ms;
    loop {
        let now = engine::now_ms();
        let wait = next_look.saturating_sub(now);
        let wait = if p.show.at_rest() { wait } else { wait.min(20) };
        let Some(events) = poll_raw(cx, wait, sim) else {
            CX.with(|x| x.set(std::ptr::null_mut()));
            // For tuning the greys: the engine's last picture and palette, raw.
            if let Some(path) = std::env::var_os("INKFIEND_DUMP") {
                let mut raw = engine::frame().to_vec();
                raw.extend(engine::palette().unwrap_or_default());
                let _ = std::fs::write(path, raw);
            }
            return End::ScriptEnd;
        };
        if sim {
            // The script's clock jumps from event to event: the game runs through the time up
            // to these, with the buttons as they were, looked at as often as on the reader.
            let t = sim_time(&events);
            while next_look <= t {
                engine::advance_to(next_look);
                p.look();
                next_look = engine::now_ms() + look_ms;
                p.flush(cx, c, engine::now_ms());
            }
            engine::advance_to(t);
        }
        let mut poke = false;
        let mut light = false;
        let mut quit = false;
        let mut slept = false;
        for e in events {
            if trace() {
                eprintln!("event {e:?}");
            }
            match e {
                Event::Touch { id: u32::MAX, .. } => {}
                Event::Touch {
                    id,
                    phase: TouchPhase::Down,
                    x,
                    y,
                    ..
                } => {
                    let b = pad::hit(x, y);
                    if b & Btn::Run.bit() != 0 {
                        held.run = !held.run;
                    }
                    if b & Btn::Light.bit() != 0 {
                        light = true;
                    }
                    held.touches.retain(|t| t.0 != id);
                    held.touches.push((id, b & !Btn::Run.bit()));
                    poke = true;
                }
                Event::Touch {
                    id,
                    phase: TouchPhase::Move,
                    x,
                    y,
                    ..
                } => {
                    if let Some(t) = held.touches.iter_mut().find(|t| t.0 == id) {
                        // Sliding onto Run or Light does not press them.
                        let b = pad::hit(x, y) & !(Btn::Run.bit() | Btn::Light.bit());
                        if b != t.1 & !Btn::Light.bit() {
                            t.1 = b;
                            poke = true;
                        }
                    }
                }
                Event::Touch {
                    id,
                    phase: TouchPhase::Up,
                    ..
                } => {
                    held.touches.retain(|t| t.0 != id);
                    poke = true;
                }
                Event::Key { key: k, down, .. } => {
                    let b = match k {
                        Key::PageForward => Some(Btn::Fire),
                        Key::PageBack => Some(Btn::Use),
                        Key::Menu | Key::Back => Some(Btn::Menu),
                        Key::Enter => Some(Btn::Enter),
                        Key::Home if down => {
                            quit = true;
                            None
                        }
                        Key::Power if down => {
                            slept = true;
                            None
                        }
                        _ => None,
                    };
                    if let Some(b) = b {
                        if down {
                            held.keys |= b.bit();
                        } else {
                            held.keys &= !b.bit();
                        }
                        poke = true;
                    }
                }
                Event::Typed {
                    code,
                    down,
                    repeat,
                    ch,
                    ..
                } => {
                    if let Some(k) = typed_key(code, ch) {
                        if !repeat {
                            engine::press(k, down);
                            poke = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if quit {
            // Through the engine's own quit, which keeps its settings.
            engine::quit();
        }
        if slept {
            sleep(cx);
            held = Held {
                run: held.run,
                ..Held::default()
            };
            cx.platform_mut().display.game_mode(true);
            pad::draw_all(c, held.bits(), held.run);
            p.blit_all(c);
            whole(cx, c, Waveform::Gc16);
            drawn = (held.bits(), held.run);
            next_look = engine::now_ms();
        }
        if light {
            settings.light = settings.light.next();
            settings.save(cx);
            set_light(&mut p, settings.light);
            for i in 0..COLS * ROWS {
                p.show.mark(i);
            }
        }
        held.send();
        let now_held = (held.bits() & !Btn::Light.bit(), held.run);
        let light_down = held.touches.iter().any(|t| t.1 & Btn::Light.bit() != 0);
        let now_drawn = (
            now_held.0 | if light_down { Btn::Light.bit() } else { 0 },
            now_held.1,
        );
        if now_drawn != drawn {
            let rects = pad::redraw(c, drawn, now_drawn);
            let list: Vec<Refresh> = rects
                .into_iter()
                .map(|rect| Refresh {
                    rect,
                    waveform: Waveform::A2,
                    full: false,
                })
                .collect();
            let _ = present(cx, c, &list);
            drawn = now_drawn;
        }
        let now = engine::now_ms();
        if poke || now >= next_look {
            p.look();
            next_look = engine::now_ms() + look_ms;
        }
        p.flush(cx, c, engine::now_ms());
    }
}

fn message_in_picture(c: &mut Canvas, s: &str) {
    text::mid(c, s, PICTURE, 5, PAPER);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_keys_reach_the_engine() {
        assert_eq!(typed_key(103, None), Some(key::UP));
        assert_eq!(typed_key(30, Some('A')), Some(b'a'));
        assert_eq!(typed_key(28, None), Some(key::ENTER));
        assert_eq!(typed_key(59, None), Some(key::F1));
        assert_eq!(typed_key(200, None), None);
    }
}
