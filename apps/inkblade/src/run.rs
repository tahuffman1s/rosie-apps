//! The app's loop: the title, the game, its pauses.
//!
//! While a game is played the world moves on in steps of 20 ms, and its picture is drawn
//! and sent every [`LOOK_MS`], or at once when a button goes down: the first dots of a
//! slash are on their way to the panel in the same moment.

use std::time::{Duration, Instant};

use rosie_app::rosie_platform::{Event, Key, Refresh, TouchPhase, Waveform};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;

use crate::math::{v2, Rng, V2};
use crate::pace::{self, Sender};
use crate::pad::{self, Btn, Hud, Look, Stick, BELOW, HUD, PICTURE, SH, SW};
use crate::raster::{Raster, COLS, N, TILE, W};
use crate::store::Kept;
use crate::text;
use crate::world::{Phase, Run, Want, World, DT};
use crate::{raster, scene};

/// How often the picture is drawn and sent (ms).
pub const LOOK_MS: u64 = 40;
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
    Hands,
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
        self.c.fill_rect(BELOW, PAPER);
        let mut y = BELOW.y + 22;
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
                "A KNIGHT OF INK, A BLADE, AND BLOTS".into()
            };
            let y = 806;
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
            let motion = if k.steady { "STEADY" } else { "SMOOTH" };
            let hand = if k.left_handed { "RIGHT" } else { "LEFT" };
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
                item(Pick::Hands, format!("STICK: {hand}"), 12, y2 + 112, 392, 96),
                item(Pick::How, "HOW TO PLAY", 420, y2 + 112, 392, 96),
                item(Pick::Close, "CLOSE", 12, y2 + 224, 800, 84),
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
                Pick::Motion => self.kept.steady = !self.kept.steady,
                Pick::Hands => self.kept.left_handed = !self.kept.left_handed,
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
            self.show(BELOW, Waveform::Du, false);
        }
    }

    fn how(&mut self) -> Done<()> {
        const TEXT: &str = "THE STICK walks. Put a thumb on the ring and lean it.\n\
\n\
SLASH: hold it. The blade turns to the nearest foe by itself. Every third slash goes all \
the way round and throws foes back: over the edge, if it is near.\n\
\n\
DASH: nothing hurts you while you dash. Dash THROUGH a blow and the foes are slow for a \
moment. A dash also crosses gaps; one that ends in the dark costs a heart.\n\
\n\
MARKS on the floor show where a blow will land. It lands when the mark is full.\n\
\n\
BURST clears the space around you. Hits and close calls fill it.\n\
\n\
GIFTS: a cleared floor gives three. Walk to one to take it and go on.\n\
\n\
PAGE FORWARD slashes, PAGE BACK dashes. On a keyboard: arrows, Space, X, C, and Esc.";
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
            if !g.send.at_rest() {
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
            // A button starts a new picture at once.
            if g.poke || now >= g.next_look {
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
        scene::room(&mut self.r, g.w.isle, g.w.run.floor);
        self.whole(g);
    }

    /// The whole screen of the game, drawn anew.
    fn whole(&mut self, g: &mut Game) {
        self.r.begin();
        scene::draw(&mut self.r, &g.w);
        self.r.finish(&mut g.changed);
        self.c.fill(PAPER);
        self.blit_all();
        g.look = g.now_look();
        pad::draw_all(&mut self.c, g.look);
        g.hud = g.now_hud();
        pad::hud(&mut self.c, None, g.hud);
        self.show(Rect::new(0, 0, SW as u32, SH as u32), Waveform::Gc16, true);
        g.send.redrawn();
        g.clock = self.now();
        g.next_look = g.clock + LOOK_MS;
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
            g.send.flying(list.len(), self.now());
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
        for (at, size) in std::mem::take(&mut g.w.spills) {
            scene::spill(&mut self.r, at, size, &mut g.rng);
        }
        self.r.begin();
        scene::draw(&mut self.r, &g.w);
        self.r.finish(&mut g.changed);
        for k in 0..g.changed.len() {
            let i = g.changed[k];
            // A dot that turned and turned back before it was sent is nothing to send.
            if self.same(i) && !g.late[i] {
                g.send.unmark(i);
            } else {
                g.send.mark(i);
            }
        }
        g.next_look = now + LOOK_MS;
        self.controls(g);
        self.flush(g);
    }

    /// Whether tile `i` is in the canvas as it is in the picture.
    fn same(&self, i: usize) -> bool {
        let (x, y) = (i % COLS * TILE, i / COLS * TILE);
        (y..y + TILE).all(|row| {
            let o = (PICTURE.y as usize + row) * SW as usize + PICTURE.x as usize + x;
            self.r.dots[row * W + x..row * W + x + TILE] == self.c.pixels[o..o + TILE]
        })
    }

    /// Send what is due.
    fn flush(&mut self, g: &mut Game) {
        let now = self.now();
        let Some(out) = g.send.step(now) else {
            return;
        };
        let mut tiles = Vec::with_capacity(out.tiles.len());
        for &i in &out.tiles {
            if self.blit(i) || g.late[i] {
                g.late[i] = false;
                tiles.push(i);
            }
        }
        if tiles.is_empty() {
            return;
        }
        let waveform = if out.leave {
            Waveform::Du
        } else if self.cx.platform_mut().display.caps().fast {
            Waveform::Fast
        } else {
            Waveform::A2
        };
        let t = TILE as u32;
        let list: Vec<Refresh> = pace::rects(&tiles, g.send.most_rects(now))
            .iter()
            .map(|r| Refresh {
                rect: Rect::new(
                    PICTURE.x + (r.col * TILE) as i32,
                    PICTURE.y + (r.row * TILE) as i32,
                    r.cols as u32 * t,
                    r.rows as u32 * t,
                ),
                waveform,
                full: false,
            })
            .collect();
        if self.trace {
            eprintln!("t={now} tiles={} rects={}", tiles.len(), list.len());
        }
        if self.present(&list) {
            g.send.flying(list.len(), now);
        } else {
            for &i in &tiles {
                g.late[i] = true;
            }
            g.send.not_sent(&tiles, now);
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
            item(Pick::Resume, "GO ON", 12, 776, 800, 150),
            item(Pick::Title, "TITLE", 12, 946, 392, 110),
            item(Pick::Close, "CLOSE", 420, 946, 392, 110),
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
            item(Pick::New, "AGAIN", 12, 800, 800, 170),
            item(Pick::Title, "TITLE", 12, 990, 392, 110),
            item(Pick::Close, "CLOSE", 420, 990, 392, 110),
        ];
        self.draw_menu(&lines, &items);
        // The strip shows the last heart gone.
        pad::hud(&mut self.c, None, g.now_hud());
        self.show(HUD, Waveform::Du, false);
        self.show(BELOW, Waveform::Gl16, false);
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
    send: Sender,
    rng: Rng,
    left_handed: bool,
    /// Fingers: which, and what they are on.
    stick: Option<(u32, Stick)>,
    fingers: Vec<(u32, Option<Btn>)>,
    /// Buttons held by keys, and the way the arrows ask for (up, down, left, right).
    keys: u8,
    arrows: [bool; 4],
    slashed: bool,
    dashed: bool,
    burst: bool,
    /// Something was pressed: draw at once.
    poke: bool,
    /// Up to when the world has moved on (ms).
    clock: u64,
    next_look: u64,
    /// The last input (ms).
    touched: u64,
    changed: Vec<usize>,
    /// Tiles in the canvas that the panel did not take.
    late: Vec<bool>,
    owed: Vec<Rect>,
    look: Look,
    hud: Hud,
}

impl Game {
    fn new(w: World, kept: &Kept) -> Game {
        Game {
            rng: Rng::new(w.run.seed),
            w,
            send: Sender::new(kept.gap_ms()),
            left_handed: kept.left_handed,
            stick: None,
            fingers: Vec::new(),
            keys: 0,
            arrows: [false; 4],
            slashed: false,
            dashed: false,
            burst: false,
            poke: false,
            clock: 0,
            next_look: 0,
            touched: 0,
            changed: Vec::new(),
            late: vec![false; raster::N],
            owed: Vec::new(),
            look: Look::default(),
            hud: Hud::default(),
        }
    }

    fn let_go(&mut self) {
        self.stick = None;
        self.fingers.clear();
        self.keys = 0;
        self.arrows = [false; 4];
        (self.slashed, self.dashed, self.burst) = (false, false, false);
    }

    fn down(&self) -> u8 {
        self.fingers
            .iter()
            .filter_map(|f| f.1)
            .fold(self.keys, |a, b| a | b.bit())
    }

    /// Nothing is held.
    fn idle(&self) -> bool {
        self.stick.is_none() && self.fingers.is_empty() && self.keys == 0
    }

    fn now_look(&self) -> Look {
        Look {
            left_handed: self.left_handed,
            down: self.down(),
            ink: (self.w.run.ink / 10.0) as u8,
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

    /// What is asked for in the next step; a press is asked for once.
    fn want(&mut self) -> Want {
        let [up, down, left, right] = self.arrows.map(|a| a as u8 as f32);
        let arrows = v2(right - left, up - down).unit();
        let want = Want {
            go: self.stick.map_or(V2::default(), |s| s.1.way()) + arrows,
            slash: self.down() & Btn::Slash.bit() != 0,
            slashed: std::mem::take(&mut self.slashed),
            dashed: std::mem::take(&mut self.dashed),
            burst: self.burst,
        };
        // The world takes a burst only while it moves.
        if self.w.stop <= 0.0 {
            self.burst = false;
        }
        want
    }

    fn press(&mut self, b: Btn) -> Ask {
        self.poke = true;
        match b {
            Btn::Slash => self.slashed = true,
            Btn::Dash => self.dashed = true,
            Btn::Burst => self.burst = true,
            Btn::Pause => return Ask::Pause,
        }
        Ask::Nothing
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
                        if let Some(b) = pad::hit(x, y, self.left_handed) {
                            self.fingers.push((id, Some(b)));
                            if let Ask::Pause = self.press(b) {
                                ask = Ask::Pause;
                            }
                        } else if pad::on_stick(x, y, self.left_handed) {
                            self.stick = Some((id, Stick::down(x, y, self.left_handed)));
                            self.poke = true;
                        }
                    }
                    TouchPhase::Move => {
                        if let Some((s, stick)) = self.stick.as_mut() {
                            if *s == id {
                                stick.move_to(x, y);
                                continue;
                            }
                        }
                        let b = pad::hit(x, y, self.left_handed);
                        let f = self.fingers.iter_mut().find(|f| f.0 == id && f.1 != b);
                        if let Some(f) = f {
                            f.1 = b.filter(|b| *b != Btn::Pause);
                            // A thumb that rolls from one button to another presses it.
                            if let Some(b) = f.1 {
                                self.press(b);
                            }
                        }
                    }
                    _ => {
                        self.fingers.retain(|f| f.0 != id);
                        if self.stick.is_some_and(|s| s.0 == id) {
                            self.stick = None;
                            self.poke = true;
                        }
                    }
                },
                Event::Key { key, down, .. } => {
                    let b = match key {
                        Key::PageForward | Key::Enter => Btn::Slash,
                        Key::PageBack => Btn::Dash,
                        Key::Menu | Key::Back if down => return Ask::Pause,
                        Key::Home if down => return Ask::Home,
                        Key::Power if down => return Ask::Sleep,
                        _ => continue,
                    };
                    self.key(b, down);
                }
                Event::Typed {
                    code,
                    down,
                    repeat: false,
                    ..
                } => {
                    let arrow = match code {
                        103 | 17 => Some(0),
                        108 | 31 => Some(1),
                        105 | 30 => Some(2),
                        106 | 32 => Some(3),
                        _ => None,
                    };
                    if let Some(a) = arrow {
                        self.arrows[a] = down;
                        self.poke = true;
                        continue;
                    }
                    match code {
                        57 | 44 | 36 | 28 => self.key(Btn::Slash, down),
                        45 | 42 | 54 | 37 => self.key(Btn::Dash, down),
                        46 | 38 => self.key(Btn::Burst, down),
                        1 | 25 if down => return Ask::Pause,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // Nothing to press once it is over; and a pause would only be in the way.
        if self.w.phase == Phase::Over {
            return Ask::Nothing;
        }
        ask
    }

    fn key(&mut self, b: Btn, down: bool) {
        if down {
            self.keys |= b.bit();
            self.press(b);
        } else {
            self.keys &= !b.bit();
        }
    }
}
