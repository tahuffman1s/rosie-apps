//! The app's loop: the title, the game, its pauses.
//!
//! While a game is played the world moves on in steps of 20 ms, and its picture is drawn
//! and sent every [`LOOK_MS`]. While a finger draws, the world stands nearly still and all
//! the panel has to do is the line: it is drawn as the finger moves, up to every [`PEN_MS`].

use std::time::{Duration, Instant};

use rosie_app::rosie_platform::{Event, Key, Refresh, TouchPhase, Waveform};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;

use crate::math::{Rng, V2};
use crate::pace;
use crate::pad::{self, Btn, Hud, Look, HUD, MENU, PICTURE, SH, SW};
use crate::raster::{Raster, COLS, H, N, TILE, W};
use crate::store::Kept;
use crate::text;
use crate::world::{length, Phase, Run, Want, World, DT};
use crate::{raster, scene};
use tusche::present::{Flush, Foresee, Options, Presenter, Rest};
use tusche::Join;

/// How often the picture is drawn and sent (ms).
pub const LOOK_MS: u64 = 40;
/// The same while a finger draws (ms): two frames of the panel.
const PEN_MS: u64 = 24;
const STEP_MS: u64 = (DT * 1000.0) as u64;
/// Nothing touched for this long: the game pauses by itself.
const AWAY_MS: u64 = 40_000;

pub enum End {
    Exit,
    /// The sim's script was used up.
    ScriptEnd,
}

/// `INKBLADE_TRACE`: what goes to the panel, on stderr.
fn trace() -> bool {
    std::env::var_os("INKBLADE_TRACE").is_some()
}

struct App<'a> {
    cx: &'a mut Ctx,
    c: Canvas,
    r: Raster,
    kept: Kept,
    sim: bool,
    began: Instant,
    /// The sim's clock (ms): the script's.
    sim_ms: u64,
    trace: bool,
}

/// What a menu under the picture was answered with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pick {
    New,
    GoOn,
    Pace,
    Motion,
    Dots,
    Still,
    How,
    Title,
    Resume,
    Close,
}

struct Item {
    pick: Pick,
    label: String,
    area: Rect,
}

fn item(pick: Pick, label: impl Into<String>, x: i32, y: i32, w: u32, h: u32) -> Item {
    Item {
        pick,
        label: label.into(),
        area: Rect::new(x, y, w, h),
    }
}

/// How a game ended.
enum Left {
    Title,
    Again,
}

pub fn run(cx: &mut Ctx) -> End {
    let sim = cx.platform_mut().name == "sim";
    let kept = Kept::load(&cx.env().data);
    let mut app = App {
        cx,
        c: Canvas::new(SW as u32, SH as u32),
        r: Raster::default(),
        kept,
        sim,
        began: Instant::now(),
        sim_ms: 0,
        trace: trace(),
    };
    if app.kept.blue {
        app.r.set_blue(true);
    }
    let end = app.all().unwrap_err();
    let _ = app
        .cx
        .platform_mut()
        .display
        .wait_idle(Duration::from_secs(1));
    app.cx.platform_mut().display.game_mode(false);
    end
}

type Done<T> = Result<T, End>;

impl App<'_> {
    fn now(&self) -> u64 {
        if self.sim {
            self.sim_ms
        } else {
            self.began.elapsed().as_millis() as u64
        }
    }

    fn save(&self) {
        self.kept.save(&self.cx.env().data);
    }

    fn present(&mut self, list: &[Refresh]) -> bool {
        self.cx
            .platform_mut()
            .display
            .present(&self.c.frame(), list)
            .is_ok()
    }

    fn show(&mut self, rect: Rect, waveform: Waveform, full: bool) {
        let one = [Refresh {
            rect,
            waveform,
            full,
        }];
        // A menu or a new floor must arrive: wait for the panel if it is full.
        for _ in 0..20 {
            if self.present(&one) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Wait for input. The sim's clock is left as it was: a game first runs up to it.
    fn poll(&mut self, wait_ms: u64) -> Done<Vec<Event>> {
        let events = self
            .cx
            .platform_mut()
            .input
            .poll(Some(Duration::from_millis(wait_ms.max(1))))
            .unwrap_or_default();
        if self.sim && events.is_empty() {
            return Err(End::ScriptEnd);
        }
        Ok(events)
    }

    fn sleep(&mut self) {
        let p = self.cx.platform_mut();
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

    /// The renderer's picture into the canvas, all of it.
    fn blit_all(&mut self) {
        for i in 0..N {
            self.blit(i);
        }
    }

    /// Tile `i` into the canvas. Returns whether it was different there.
    fn blit(&mut self, i: usize) -> bool {
        let (x, y) = (i % COLS * TILE, i / COLS * TILE);
        let mut new = false;
        for row in y..y + TILE {
            let o = (PICTURE.y as usize + row) * SW as usize + PICTURE.x as usize + x;
            let from = &self.r.dots[row * W + x..row * W + x + TILE];
            let to = &mut self.c.pixels[o..o + TILE];
            if to != from {
                to.copy_from_slice(from);
                new = true;
            }
        }
        new
    }

    fn all(&mut self) -> Done<std::convert::Infallible> {
        let mut again = false;
        loop {
            if !again {
                self.title()?;
            }
            let run = match self.kept.run.clone() {
                Some(r) => r,
                None => self.new_run(),
            };
            again = matches!(self.play(run)?, Left::Again);
        }
    }

    fn new_run(&mut self) -> Run {
        self.kept.runs += 1;
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u32);
        let seed = if self.sim { 1 } else { clock };
        Run::new(Rng::new(seed ^ self.kept.runs).roll())
    }

    // Menus.

    /// Draw the part under the picture as a menu.
    fn draw_menu(&mut self, lines: &[String], items: &[Item]) {
        self.c.fill_rect(MENU, PAPER);
        let mut y = MENU.y + 22;
        for l in lines {
            text::line(&mut self.c, l, 16, y, 3, INK);
            y += 34;
        }
        for i in items {
            let scale = if i.area.w > 360 { 6 } else { 4 };
            let scale = if text::width(&i.label, scale) > i.area.w as i32 - 24 {
                3
            } else {
                scale
            };
            pad::button(&mut self.c, i.area, &i.label, scale, false);
        }
    }

    /// Wait until one of the items is chosen. `first` is what Enter chooses.
    fn ask(&mut self, items: &[Item], first: Pick, back: Pick) -> Done<Pick> {
        loop {
            for e in self.poll(60_000)? {
                self.sim_ms = self.sim_ms.max(e.time_ms());
                let pick = match e {
                    Event::Touch {
                        id,
                        phase: TouchPhase::Down,
                        x,
                        y,
                        ..
                    } if id != u32::MAX => {
                        let Some(i) = items.iter().find(|i| i.area.contains(x, y)) else {
                            continue;
                        };
                        pad::button(&mut self.c, i.area, &i.label, 4, true);
                        self.show(i.area, Waveform::A2, false);
                        i.pick
                    }
                    Event::Key {
                        key, down: true, ..
                    } => match key {
                        Key::Home => return Err(End::Exit),
                        Key::Power => {
                            self.sleep();
                            self.show(Rect::new(0, 0, SW as u32, SH as u32), Waveform::Gc16, true);
                            continue;
                        }
                        Key::Back | Key::Menu => back,
                        Key::Enter | Key::PageForward => first,
                        _ => continue,
                    },
                    Event::Typed {
                        code,
                        down: true,
                        repeat: false,
                        ..
                    } => match code {
                        1 => back,
                        28 | 96 | 57 => first,
                        _ => continue,
                    },
                    _ => continue,
                };
                return Ok(pick);
            }
        }
    }

    fn title(&mut self) -> Done<()> {
        self.cx.platform_mut().display.game_mode(false);
        self.c.fill(PAPER);
        scene::title(&mut self.r);
        self.blit_all();
        let k = |k: &Kept| {
            let best = if k.best_floor > 0 {
                format!("BEST: {}, FLOOR {}", k.best_score, k.best_floor)
            } else {
                "DRAW IT. CUT IT OUT. TURN THE PAGE.".into()
            };
            let y = 832;
            let go_on = k.run.as_ref().map(|r| format!("GO ON: FLOOR {}", r.floor));
            let mut items = vec![];
            let mut y2 = y - 86;
            if let Some(l) = go_on {
                items.push(item(Pick::GoOn, l, 12, y2, 392, 124));
                items.push(item(Pick::New, "NEW RUN", 420, y2, 392, 124));
            } else {
                items.push(item(Pick::New, "PLAY", 12, y2, 800, 124));
            }
            y2 += 144;
            let motion = k.motion_name();
            let dots = if k.blue { "BLUE" } else { "ORDERED" };
            items.extend([
                item(
                    Pick::Pace,
                    format!("FOES: {}", k.pace_name()),
                    12,
                    y2,
                    392,
                    96,
                ),
                item(Pick::Motion, format!("MOTION: {motion}"), 420, y2, 392, 96),
                item(Pick::How, "HOW TO PLAY", 12, y2 + 112, 392, 96),
                item(Pick::Close, "CLOSE", 420, y2 + 112, 392, 96),
                item(Pick::Dots, format!("DOTS: {dots}"), 12, y2 + 220, 392, 78),
                item(
                    Pick::Still,
                    format!("STILL: {}", if k.clean { "CLEANED" } else { "AS IT IS" }),
                    420,
                    y2 + 220,
                    392,
                    78,
                ),
            ]);
            (vec![best], items)
        };
        let (lines, mut items) = k(&self.kept);
        self.draw_menu(&lines, &items);
        self.show(Rect::new(0, 0, SW as u32, SH as u32), Waveform::Gc16, true);
        loop {
            let first = items[0].pick;
            match self.ask(&items, first, Pick::Close)? {
                Pick::New => {
                    self.kept.run = None;
                    return Ok(());
                }
                Pick::GoOn => return Ok(()),
                Pick::Pace => self.kept.pace = (self.kept.pace + 1) % 3,
                Pick::Motion => self.kept.next_motion(),
                // A picture that stands still shown once more in greys, or left alone.
                Pick::Still => self.kept.clean = !self.kept.clean,
                Pick::Dots => {
                    // The whole picture in the other dots.
                    self.kept.blue = !self.kept.blue;
                    self.r.set_blue(self.kept.blue);
                    self.save();
                    return self.title();
                }
                Pick::How => {
                    self.how()?;
                    return self.title();
                }
                _ => return Err(End::Exit),
            }
            self.save();
            let (lines, new) = k(&self.kept);
            items = new;
            self.draw_menu(&lines, &items);
            self.show(MENU, Waveform::Du, false);
        }
    }

    fn how(&mut self) -> Done<()> {
        const TEXT: &str = "DRAW A LINE. While your finger is down, time nearly stands still. \
Lift it, and the knight runs the line, cutting all it crosses, once for each crossing. \
Nothing hurts it on its way.\n\
\n\
DRAW A RING, and that piece of the island falls out with all who stand on it. It is gone \
for good: leave yourself some floor.\n\
\n\
TURN THE PAGE with a page key or the corner below. Who was here is under the paper now, a \
harmless stain, but in a while they come through. Rings cut both sides.\n\
\n\
INK is what a line costs. It comes back slowly, and at once when a line goes through spilt \
ink. A short step is always free.\n\
\n\
MARKS show where a blow will land when they are full. Run through one as it lands and the \
foes are slow for a moment.\n\
\n\
GIFTS: draw a line to one of the three to go on.\n\
\n\
To take a line back, end it below the picture.";
        self.c.fill(PAPER);
        text::line(&mut self.c, "HOW TO PLAY", 16, 60, 7, INK);
        self.c
            .fill_rect(Rect::new(16, 126, (SW - 32) as u32, 6), INK);
        let mut y = 152;
        for l in text::wrap(TEXT, 44) {
            text::line(&mut self.c, &l, 16, y, 3, INK);
            y += if l.is_empty() { 18 } else { 33 };
        }
        let items = [item(Pick::Close, "BACK", 12, 1086, 800, 96)];
        pad::button(&mut self.c, items[0].area, "BACK", 5, false);
        self.show(Rect::new(0, 0, SW as u32, SH as u32), Waveform::Gc16, true);
        self.ask(&items, Pick::Close, Pick::Close).map(|_| ())
    }

    // The game.

    fn play(&mut self, run: Run) -> Done<Left> {
        let mut g = Game::new(World::new(run, self.kept.speed()), &self.kept);
        self.enter(&mut g);
        loop {
            let now = self.now();
            let mut wait = g.next_look.saturating_sub(now);
            if !g.show.at_rest() {
                wait = wait.min(20);
            }
            let events = self.poll(wait)?;
            if self.sim {
                // The script's clock jumps from event to event: the game runs up to it, with
                // the buttons as they were, looked at as often as on the reader.
                let t = events.iter().map(|e| e.time_ms()).max().unwrap_or(0);
                while g.next_look <= t && !g.w.over() && !g.w.left() {
                    self.sim_ms = g.next_look;
                    self.look(&mut g);
                }
                self.sim_ms = self.sim_ms.max(t);
            }
            let now = self.now();
            if !events.is_empty() {
                g.touched = now;
            }
            let ask = g.input(&events);
            match ask {
                Ask::Home => return Err(End::Exit),
                Ask::Sleep => {
                    self.sleep();
                    if let Some(left) = self.pause(&mut g)? {
                        return Ok(left);
                    }
                    continue;
                }
                Ask::Pause => {
                    if let Some(left) = self.pause(&mut g)? {
                        return Ok(left);
                    }
                    continue;
                }
                Ask::Nothing => {}
            }
            if now.saturating_sub(g.touched) > AWAY_MS && g.idle() {
                if let Some(left) = self.pause(&mut g)? {
                    return Ok(left);
                }
                continue;
            }
            self.controls(&mut g);
            // A line begun or let go shows at once; one being drawn, as often as is any use.
            if g.poke && g.pen.is_some() {
                g.next_look = g.next_look.min(g.looked + PEN_MS.min(self.kept.look_ms()));
            }
            if g.poke && g.pen.is_none() || now >= g.next_look {
                self.look(&mut g);
            } else {
                self.flush(&mut g);
            }
            if g.w.left() {
                g.w = g.w.next();
                self.enter(&mut g);
            } else if g.w.over() {
                return self.over(g);
            }
        }
    }

    /// A floor begins: kept, drawn whole, and every ghost of the last one flashed away.
    fn enter(&mut self, g: &mut Game) {
        self.kept.run = Some(g.w.run.clone());
        self.save();
        self.cx.platform_mut().display.game_mode(true);
        scene::room(&mut self.r, &g.w.isle, &g.w.pools);
        self.whole(g);
    }

    /// The whole screen of the game, drawn anew.
    fn whole(&mut self, g: &mut Game) {
        self.r.begin();
        let pen = g.plan();
        scene::draw(&mut self.r, &g.w, pen.as_ref());
        self.r.finish(&mut g.changed);
        self.c.fill(PAPER);
        self.blit_all();
        g.look = g.now_look();
        pad::draw_all(&mut self.c, g.look);
        g.hud = g.now_hud();
        pad::hud(&mut self.c, None, g.hud);
        self.show(Rect::new(0, 0, SW as u32, SH as u32), Waveform::Gc16, true);
        g.show.redrawn(&tusche::Frame {
            pixels: &self.c.pixels,
            width: SW as usize,
            height: SH as usize,
        });
        g.clock = self.now();
        g.next_look = g.clock + self.kept.look_ms();
        g.touched = g.clock;
    }

    /// The buttons and the strip, where they look different.
    fn controls(&mut self, g: &mut Game) {
        let (look, hud) = (g.now_look(), g.now_hud());
        let mut rects = Vec::new();
        if look != g.look {
            rects = pad::redraw(&mut self.c, g.look, look);
        }
        if hud != g.hud {
            rects.extend(pad::hud(&mut self.c, Some(g.hud), hud));
        }
        // Those the panel had no room for go with the next.
        rects.append(&mut g.owed);
        (g.look, g.hud) = (look, hud);
        if rects.is_empty() {
            return;
        }
        let list: Vec<Refresh> = rects
            .iter()
            .map(|r| Refresh {
                rect: *r,
                waveform: Waveform::A2,
                full: false,
            })
            .collect();
        if self.present(&list) {
            let now = self.now();
            g.show.sender().flying(list.len(), now);
        } else {
            g.owed = rects;
        }
    }

    /// Run the game to now, draw it and send what changed.
    fn look(&mut self, g: &mut Game) {
        let now = self.now();
        // A button may begin its step up to one early, so that this picture shows it.
        if g.poke {
            g.clock = g.clock.min(now.saturating_sub(STEP_MS));
            g.poke = false;
        }
        // After a long wait (a busy reader) the game goes on from where it was.
        if now.saturating_sub(g.clock) > 200 {
            g.clock = now - 200;
        }
        while g.clock + STEP_MS <= now {
            g.clock += STEP_MS;
            let want = g.want();
            g.w.step(&want);
        }
        if std::mem::take(&mut g.w.stale) {
            scene::room(&mut self.r, &g.w.isle, &g.w.pools);
        }
        self.r.begin();
        let pen = g.plan();
        scene::draw(&mut self.r, &g.w, pen.as_ref());
        self.r.finish(&mut g.changed);
        for k in 0..g.changed.len() {
            let i = g.changed[k];
            // A dot that turned and turned back before it was sent is nothing to send.
            if self.same(i) && g.show.is_shown(i, &self.c.pixels, SW as usize) {
                g.show.sender().unmark(i);
            } else {
                g.show.mark(i);
            }
        }
        g.next_look = now + self.kept.look_ms();
        g.looked = now;
        self.controls(g);
        if std::mem::take(&mut g.w.turned) {
            self.wipe(g);
        }
        self.flush(g);
    }

    /// The page turns: the other side comes in from the right, strip by strip, as fast as
    /// the panel starts them.
    fn wipe(&mut self, g: &mut Game) {
        const STRIPS: usize = 8;
        let quick = self.quick();
        for k in (0..STRIPS).rev() {
            let cols = k * COLS / STRIPS..(k + 1) * COLS / STRIPS;
            for i in (0..N).filter(|i| cols.contains(&(i % COLS))) {
                self.blit(i);
                g.show.sender().unmark(i);
            }
            let rect = Rect::new(
                PICTURE.x + (cols.start * TILE) as i32,
                PICTURE.y,
                (cols.len() * TILE) as u32,
                H as u32,
            );
            self.show(rect, quick, false);
            // The panel has these tiles as the canvas has them now.
            for i in (0..N).filter(|i| cols.contains(&(i % COLS))) {
                g.show.sent(i, &self.c.pixels, SW as usize);
            }
            let now = self.now();
            g.show.sender().flying(1, now);
            if !self.sim {
                std::thread::sleep(Duration::from_millis(18));
            }
        }
        // The game waited for it.
        g.clock = self.now();
        g.next_look = g.clock + self.kept.look_ms();
    }

    /// The panel's quickest mode.
    fn quick(&mut self) -> Waveform {
        if self.cx.platform_mut().display.caps().fast {
            Waveform::Fast
        } else {
            Waveform::A2
        }
    }

    /// Whether tile `i` is in the canvas as it is in the picture.
    fn same(&self, i: usize) -> bool {
        let (x, y) = (i % COLS * TILE, i / COLS * TILE);
        (y..y + TILE).all(|row| {
            let o = (PICTURE.y as usize + row) * SW as usize + PICTURE.x as usize + x;
            self.r.dots[row * W + x..row * W + x + TILE] == self.c.pixels[o..o + TILE]
        })
    }

    /// Send what is due: Tusche's presenter has the tiles that are due copied into the
    /// canvas, and gives the panel those that are other than it has them (those that
    /// leave the greys in the mode that drives from them, the rest in the quickest).
    fn flush(&mut self, g: &mut Game) {
        let now = self.now();
        let quick = self.quick();
        let dots = &self.r.dots;
        let mut panel = tusche_rosie::Display::new(&mut *self.cx, quick);
        let done = g.show.flush(
            now,
            &mut panel,
            &mut self.c.pixels,
            SW as usize,
            |i, _, _, pixels| {
                let (x, y) = (i % COLS * TILE, i / COLS * TILE);
                for row in y..y + TILE {
                    let o = (PICTURE.y as usize + row) * SW as usize + PICTURE.x as usize + x;
                    pixels[o..o + TILE].copy_from_slice(&dots[row * W + x..row * W + x + TILE]);
                }
            },
        );
        if let (true, Flush::Sent { tiles, updates }) = (self.trace, done) {
            eprintln!("t={now} tiles={tiles} rects={updates}");
        }
    }

    /// The game stands still until it is gone on with, or left.
    fn pause(&mut self, g: &mut Game) -> Done<Option<Left>> {
        self.cx.platform_mut().display.game_mode(false);
        let floor = g.w.run.floor;
        let lines = [
            "PAUSED".to_string(),
            format!("LEAVING KEEPS THE RUN AT FLOOR {floor}."),
        ];
        let items = [
            item(Pick::Resume, "GO ON", 12, 800, 800, 150),
            item(Pick::Title, "TITLE", 12, 970, 392, 110),
            item(Pick::Close, "CLOSE", 420, 970, 392, 110),
        ];
        self.draw_menu(&lines, &items);
        self.show(Rect::new(0, 0, SW as u32, SH as u32), Waveform::Gl16, false);
        match self.ask(&items, Pick::Resume, Pick::Resume)? {
            Pick::Resume => {
                self.cx.platform_mut().display.game_mode(true);
                g.let_go();
                self.whole(g);
                Ok(None)
            }
            Pick::Title => Ok(Some(Left::Title)),
            _ => Err(End::Exit),
        }
    }

    fn over(&mut self, g: Game) -> Done<Left> {
        let run = &g.w.run;
        let best = run.score > self.kept.best_score;
        self.kept.best_score = self.kept.best_score.max(run.score);
        self.kept.best_floor = self.kept.best_floor.max(run.floor);
        self.kept.run = None;
        self.save();
        self.cx.platform_mut().display.game_mode(false);
        let lines = [
            format!("FLOOR {}   SCORE {}", run.floor, run.score),
            format!("{} FOES", run.kills),
            if best {
                "\u{2605} YOUR BEST YET \u{2605}".into()
            } else {
                format!("BEST: {}", self.kept.best_score)
            },
        ];
        let items = [
            item(Pick::New, "AGAIN", 12, 836, 800, 170),
            item(Pick::Title, "TITLE", 12, 1026, 392, 110),
            item(Pick::Close, "CLOSE", 420, 1026, 392, 110),
        ];
        self.draw_menu(&lines, &items);
        // The strip shows the last heart gone.
        pad::hud(&mut self.c, None, g.now_hud());
        self.show(HUD, Waveform::Du, false);
        self.show(MENU, Waveform::Gl16, false);
        match self.ask(&items, Pick::New, Pick::Title)? {
            Pick::New => Ok(Left::Again),
            Pick::Title => Ok(Left::Title),
            _ => Err(End::Exit),
        }
    }
}

enum Ask {
    Nothing,
    Pause,
    Sleep,
    Home,
}

/// A game being played: the world, what is held, and what the panel has.
struct Game {
    w: World,
    /// Which tiles go out when, what the panel has, and what it refused (Tusche).
    show: Presenter,
    /// The finger that draws, and what it has drawn.
    pen: Option<(u32, Vec<V2>)>,
    /// A line let go: for the next step.
    line: Option<Vec<V2>>,
    /// Fingers on the buttons.
    fingers: Vec<(u32, Btn)>,
    turn: bool,
    /// Something was drawn or pressed: show it.
    poke: bool,
    /// Up to when the world has moved on (ms).
    clock: u64,
    next_look: u64,
    looked: u64,
    /// The last input (ms).
    touched: u64,
    changed: Vec<usize>,
    owed: Vec<Rect>,
    look: Look,
    hud: Hud,
}

impl Game {
    fn new(w: World, kept: &Kept) -> Game {
        Game {
            w,
            show: Presenter::new(
                tusche::Rect::new(PICTURE.x, PICTURE.y, W as u32, H as u32),
                TILE as u32,
                pace::pace(kept.gap_ms()),
                Options {
                    join: Join::Pieces,
                    rest: kept.clean.then(|| Rest { foresee: Some(Foresee::default()), ..Rest::default() }),
                    ..Options::default()
                },
            ),
            pen: None,
            line: None,
            fingers: Vec::new(),
            turn: false,
            poke: false,
            clock: 0,
            next_look: 0,
            looked: 0,
            touched: 0,
            changed: Vec::new(),
            owed: Vec::new(),
            look: Look::default(),
            hud: Hud::default(),
        }
    }

    fn let_go(&mut self) {
        self.pen = None;
        self.line = None;
        self.fingers.clear();
        self.turn = false;
    }

    /// Nothing is held.
    fn idle(&self) -> bool {
        self.pen.is_none() && self.fingers.is_empty()
    }

    /// The line the knight would run if the finger were lifted now.
    fn plan(&self) -> Option<scene::Pen> {
        let (_, drawn) = self.pen.as_ref()?;
        let line = self.w.plan(drawn);
        Some(scene::Pen {
            cuts: self.w.cuts(&line),
            line,
        })
    }

    fn now_look(&self) -> Look {
        let takes = self
            .pen
            .as_ref()
            .filter(|_| self.w.phase == Phase::Fight)
            .map_or(0.0, |p| length(&self.w.plan(&p.1)) * self.w.cost());
        Look {
            down: self.fingers.iter().fold(0, |a, f| a | 1 << f.1 as u8),
            ink: (self.w.ink * 0.4).round() as u8,
            takes: (takes * 0.4).round() as u8,
            turn: self.w.turn_wait <= 0.0,
        }
    }

    fn now_hud(&self) -> Hud {
        Hud {
            hp: self.w.run.hp,
            most_hp: self.w.run.most_hp,
            floor: self.w.run.floor,
            score: self.w.run.score,
        }
    }

    /// What is asked for in the next step; a line is asked for once.
    fn want(&mut self) -> Want {
        Want {
            pen: self.pen.is_some(),
            line: self.line.take(),
            turn: std::mem::take(&mut self.turn),
        }
    }

    /// The page turns under the pen: what it was drawing is gone.
    fn turn(&mut self) {
        self.turn = true;
        self.pen = None;
        self.poke = true;
    }

    /// The finger that draws is at (x, y).
    fn draw_to(&mut self, x: i32, y: i32) {
        let p = raster::Camera::default().floor((x - PICTURE.x) as f32, (y - PICTURE.y) as f32);
        if let Some((_, line)) = self.pen.as_mut() {
            // Points nearer than this are the hand's trembling.
            if line.last().is_none_or(|l| (p - *l).len() > 0.14) && line.len() < 400 {
                line.push(p);
                self.poke = true;
            }
        }
    }

    fn input(&mut self, events: &[Event]) -> Ask {
        let mut ask = Ask::Nothing;
        for e in events {
            match *e {
                Event::Touch { id: u32::MAX, .. } => {}
                Event::Touch {
                    id, phase, x, y, ..
                } => match phase {
                    TouchPhase::Down => {
                        self.fingers.retain(|f| f.0 != id);
                        if let Some(b) = pad::hit(x, y) {
                            self.fingers.push((id, b));
                            self.poke = true;
                            match b {
                                Btn::Pause => ask = Ask::Pause,
                                Btn::Turn => self.turn(),
                            }
                        } else if PICTURE.contains(x, y) && self.pen.is_none() {
                            self.pen = Some((id, Vec::new()));
                            self.draw_to(x, y);
                        }
                    }
                    TouchPhase::Move => {
                        if self.pen.as_ref().is_some_and(|p| p.0 == id) {
                            self.draw_to(x, y);
                        }
                    }
                    _ => {
                        self.fingers.retain(|f| f.0 != id);
                        self.poke = true;
                        if self.pen.as_ref().is_some_and(|p| p.0 == id) {
                            self.draw_to(x, y);
                            let line = self.pen.take().map(|p| p.1);
                            // Ended below the picture, the line is taken back.
                            if y < PICTURE.bottom() {
                                self.line = line;
                            }
                        }
                    }
                },
                Event::Key {
                    key, down: true, ..
                } => match key {
                    Key::PageForward | Key::PageBack => self.turn(),
                    Key::Menu | Key::Back => return Ask::Pause,
                    Key::Home => return Ask::Home,
                    Key::Power => return Ask::Sleep,
                    _ => {}
                },
                Event::Typed {
                    code,
                    down: true,
                    repeat: false,
                    ..
                } => match code {
                    57 | 28 | 104 | 109 => self.turn(),
                    1 | 25 => return Ask::Pause,
                    _ => {}
                },
                _ => {}
            }
        }
        // Nothing to press once it is over; and a pause would only be in the way.
        if self.w.phase == Phase::Over {
            return Ask::Nothing;
        }
        ask
    }
}
