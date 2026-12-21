//! The game: a knight of ink on islands of paper, played with a pen.
//!
//! There is no stick and no button to strike with. The player **draws a line** and the
//! knight runs it, cutting what it crosses. Three things follow from it:
//!
//! - **While the pen is on the paper, time all but stands still** ([`PEN`]). The panel is an
//!   eighth of a second behind; a game that waits for the line does not mind. The line costs
//!   ink, and so does holding the pen still.
//! - **A line that closes cuts the floor.** The island is paper: what is inside the loop
//!   falls out, for good, and with it whoever stands there. The knight does not.
//! - **The page turns.** The island has a back. Turned, everybody on this side is under it,
//!   harmless, and shows through as a stain; but they come through before long. A piece cut
//!   out is out of both sides.
//!
//! Ink spilt by the fallen is for the taking: a line drawn through it drinks it.
//! Every blow is announced by a mark on the floor, by at least [`WARN`] seconds.

use crate::isle::{area, inside, loops, Isle, Square, ARENA, ISLES};
use crate::math::{turn, v2, Rng, V2};

/// One step of the game (s).
pub const DT: f32 = 0.02;
/// How fast time goes while the pen is down.
pub const PEN: f32 = 0.06;
/// The shortest warning before a blow (s), at the game's own pace.
pub const WARN: f32 = 0.7;
/// A great blot waits on every fifth floor.
pub const GREAT: u32 = 5;

pub const HERO_R: f32 = 0.3;
/// How fast the knight runs a line.
const RUN: f32 = 22.0;
/// How near a line must pass.
const NEAR: f32 = 0.42;
const FALL_S: f32 = 0.7;
/// Ink for each unit of a line, at first.
const COST: f32 = 4.4;
/// This much of a line is free: there is always a step aside.
const FREE: f32 = 2.0;
/// Ink that comes back each second.
const REFILL: f32 = 7.0;
/// Ink that drips each second while the pen is held down.
const DRIP: f32 = 9.0;
/// The largest piece that can be cut out, at first (squares).
const CAP: f32 = 9.0;
const TURN_S: f32 = 3.0;

/// What can be chosen when a floor is cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boon {
    Mend,
    Heart,
    Edge,
    Nib,
    Well,
    Thirst,
    Wet,
    Bleed,
    Leaf,
    Shears,
}

pub const BOONS: [Boon; 10] = [
    Boon::Mend,
    Boon::Heart,
    Boon::Edge,
    Boon::Nib,
    Boon::Well,
    Boon::Thirst,
    Boon::Wet,
    Boon::Bleed,
    Boon::Leaf,
    Boon::Shears,
];

impl Boon {
    pub fn name(self) -> &'static str {
        match self {
            Boon::Mend => "MEND",
            Boon::Heart => "HEART",
            Boon::Edge => "KEEN EDGE",
            Boon::Nib => "FINE NIB",
            Boon::Well => "DEEP WELL",
            Boon::Thirst => "BLOTTER",
            Boon::Wet => "WET LINE",
            Boon::Bleed => "BLEED",
            Boon::Leaf => "THIN LEAF",
            Boon::Shears => "SHEARS",
        }
    }
    pub fn what(self) -> &'static str {
        match self {
            Boon::Mend => "HEALS TWO HEARTS",
            Boon::Heart => "ONE MORE HEART, FULL",
            Boon::Edge => "EVERY LINE CUTS DEEPER",
            Boon::Nib => "LINES COST LESS INK",
            Boon::Well => "INK COMES BACK FASTER",
            Boon::Thirst => "SPILT INK FILLS MORE",
            Boon::Wet => "YOUR LINE STAYS AND BURNS",
            Boon::Bleed => "LINES CUT THROUGH THE PAGE",
            Boon::Leaf => "TURN THE PAGE MORE OFTEN",
            Boon::Shears => "CUT OUT LARGER PIECES",
        }
    }
    /// How many times it can be taken.
    fn most(self) -> u8 {
        match self {
            Boon::Mend => 255,
            Boon::Heart => 5,
            Boon::Edge | Boon::Nib | Boon::Well => 3,
            Boon::Thirst | Boon::Wet | Boon::Leaf | Boon::Shears => 2,
            Boon::Bleed => 1,
        }
    }
}

/// What goes on from floor to floor, and is kept when the reader is put away.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub seed: u32,
    pub floor: u32,
    pub hp: i32,
    pub most_hp: i32,
    pub score: u32,
    pub kills: u32,
    pub boons: [u8; BOONS.len()],
}

impl Run {
    pub fn new(seed: u32) -> Run {
        Run {
            seed,
            floor: 1,
            hp: 5,
            most_hp: 5,
            score: 0,
            kills: 0,
            boons: [0; BOONS.len()],
        }
    }
    pub fn has(&self, b: Boon) -> u8 {
        self.boons[b as usize]
    }
    fn take(&mut self, b: Boon) {
        let n = &mut self.boons[b as usize];
        *n = n.saturating_add(1);
        match b {
            Boon::Mend => self.hp = (self.hp + 2).min(self.most_hp),
            Boon::Heart => {
                self.most_hp += 1;
                self.hp = self.most_hp;
            }
            _ => {}
        }
    }
}

/// What the player asks for in a step.
#[derive(Clone, Debug, Default)]
pub struct Want {
    /// The pen is on the paper.
    pub pen: bool,
    /// The pen was lifted: this is what it drew.
    pub line: Option<Vec<V2>>,
    pub turn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    Stand,
    Run,
    Fall,
    Dead,
}

#[derive(Clone, Debug)]
pub struct Hero {
    pub at: V2,
    pub face: f32,
    pub doing: Doing,
    /// Time in it (s).
    pub t: f32,
    /// Cannot be hurt for this long.
    pub safe: f32,
    pub hurt: f32,
    /// The line being run, and how far along it the knight is.
    pub line: Vec<V2>,
    pub gone: f32,
    /// Its loops: pieces that will fall when the line is run.
    pub loops: Vec<Vec<V2>>,
    next: Option<Vec<V2>>,
    /// Foes the knight is passing now: each pass cuts once.
    passing: Vec<u32>,
    kills: u32,
    dodged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Hops, then leaps on the knight.
    Blot,
    /// Runs its lance along a line. Runs off the edge if there is one.
    Lancer,
    /// A walking ink bottle: throws drops from afar. Full of ink.
    Bottle,
    /// Much paper: a line hardly cuts it. The floor under it is another matter.
    Block,
    /// Flies, so that no hole takes it, and goes through the page and back.
    Moth,
    /// The great blot.
    Great,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mood {
    Rise,
    Roam,
    /// The warning: about to strike.
    Warn,
    Strike,
    Rest,
    /// Cut, and out of step.
    Reel,
    Fall,
}

#[derive(Clone, Debug)]
pub struct Foe {
    pub id: u32,
    pub kind: Kind,
    pub at: V2,
    pub y: f32,
    pub face: f32,
    pub hp: i32,
    pub full: i32,
    pub mood: Mood,
    pub t: f32,
    /// How long the mood lasts.
    pub lasts: f32,
    pub flash: f32,
    pub aim: V2,
    /// On the other side of the page, and for how long yet.
    pub under: bool,
    pub comes: f32,
    from: V2,
    wait: f32,
    side: f32,
    hit: bool,
    turn: u32,
}

impl Foe {
    pub fn r(&self) -> f32 {
        match self.kind {
            Kind::Blot => 0.42,
            Kind::Lancer | Kind::Bottle => 0.38,
            Kind::Moth => 0.35,
            Kind::Block => 0.6,
            Kind::Great => 1.15,
        }
    }
    /// How far the warning or the blow has got, 0 to 1.
    pub fn part(&self) -> f32 {
        (self.t / self.lasts.max(0.01)).clamp(0.0, 1.0)
    }
    fn set(&mut self, mood: Mood, lasts: f32) {
        self.mood = mood;
        self.t = 0.0;
        self.lasts = lasts;
        self.hit = false;
    }
    pub fn alive(&self) -> bool {
        self.hp > 0 && self.mood != Mood::Fall
    }
    fn worth(&self) -> u32 {
        match self.kind {
            Kind::Blot => 10,
            Kind::Moth => 15,
            Kind::Lancer => 20,
            Kind::Bottle => 25,
            Kind::Block => 40,
            Kind::Great => 300,
        }
    }
}

/// A blow's reach on the floor.
pub const LEAP_R: f32 = 0.95;
pub const DIVE_R: f32 = 0.7;
pub const GREAT_R: f32 = 2.0;
pub const SLAM_R: f32 = 1.8;
pub const DROP_R: f32 = 1.0;
pub const CHARGE: f32 = 7.0;
pub const LANE: f32 = 0.6;

#[derive(Clone, Debug)]
pub enum Shot {
    /// A drop in the air: from, to, time, flight.
    Drop {
        from: V2,
        to: V2,
        t: f32,
        lasts: f32,
    },
    /// A ring that runs outward on the floor.
    Ring {
        at: V2,
        r: f32,
        most: f32,
        hit: bool,
    },
}

/// Bits that fly when something bursts.
#[derive(Clone, Debug)]
pub struct Bit {
    pub at: V2,
    pub y: f32,
    pub size: f32,
    go: V2,
    vy: f32,
}

/// Spilt ink. It soaks through: it is there on both sides.
#[derive(Clone, Debug)]
pub struct Pool {
    pub at: V2,
    pub size: f32,
    pub seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Fight,
    /// The floor is cleared and the three gifts stand there.
    Choose,
    /// On the way to the next floor.
    Leave,
    Over,
}

#[derive(Clone, Debug)]
pub struct Gift {
    pub at: V2,
    pub boon: Boon,
}

pub struct World {
    pub run: Run,
    pub isle: Isle,
    pub hero: Hero,
    pub ink: f32,
    pub foes: Vec<Foe>,
    pub shots: Vec<Shot>,
    pub bits: Vec<Bit>,
    pub gifts: Vec<Gift>,
    pub pools: Vec<Pool>,
    /// Pieces falling out of the floor, and for how long.
    pub pieces: Vec<(Vec<V2>, f32)>,
    /// A line that stayed wet, and for how much longer.
    pub wet: (Vec<V2>, f32),
    pub phase: Phase,
    pub phase_t: f32,
    pub time: f32,
    /// The foes are slow for this long.
    pub slow: f32,
    /// The game stands still for this long.
    pub stop: f32,
    /// The room itself changed (a cut, ink): it is to be drawn anew.
    pub stale: bool,
    /// The page was turned since this was last taken.
    pub turned: bool,
    /// Until the page can be turned again (s).
    pub turn_wait: f32,
    /// The last thing worth telling, and since when.
    pub word: (&'static str, f32),
    /// How fast the foes are (the player's setting).
    pub pace: f32,
    pub dodges: u32,
    pub cut_out: u32,
    pub best_line: u32,
    waves: Vec<Vec<(Kind, bool)>>,
    rng: Rng,
    ids: u32,
    hurt_here: bool,
    asked: bool,
}

/// Who comes, and on which side of the page.
fn waves(floor: u32, rng: &mut Rng) -> Vec<Vec<(Kind, bool)>> {
    if floor.is_multiple_of(GREAT) {
        let mut w = vec![vec![(Kind::Great, false)]];
        for k in 1..floor / GREAT {
            let kind = [Kind::Lancer, Kind::Bottle, Kind::Moth][rng.below(3)];
            w[0].push((kind, k % 2 == 0));
        }
        if floor >= 3 * GREAT {
            // And another one after it, on the back.
            w.insert(
                0,
                vec![
                    (Kind::Great, true),
                    (Kind::Blot, false),
                    (Kind::Blot, false),
                ],
            );
        }
        return w;
    }
    // One thing to learn at a time: lines, loops, the back of the page, and then the rest.
    let first: Option<&[(Kind, bool)]> = match floor {
        1 => Some(&[(Kind::Blot, false), (Kind::Blot, false)]),
        2 => Some(&[(Kind::Block, false)]),
        3 => Some(&[
            (Kind::Blot, true),
            (Kind::Blot, true),
            (Kind::Bottle, false),
        ]),
        4 => Some(&[(Kind::Lancer, false), (Kind::Blot, true)]),
        6 => Some(&[(Kind::Moth, false), (Kind::Moth, true)]),
        _ => None,
    };
    let mut left = 3 + floor as i32 * 2;
    let n = if floor < 3 { 2 } else { 3 };
    let each = (left + n - 1) / n;
    let mut out = Vec::new();
    while left > 0 {
        let mut wave = Vec::new();
        let mut room = each.min(left);
        left -= room;
        while room > 0 && wave.len() < 7 {
            let known = [1, 1, 2, 3, 4, 4][floor.min(5) as usize] + (floor > 6) as usize;
            let (k, cost) = [
                (Kind::Blot, 1),
                (Kind::Block, 3),
                (Kind::Bottle, 2),
                (Kind::Lancer, 2),
                (Kind::Moth, 2),
            ][rng.below(known)];
            let under = floor >= 3 && rng.below(5) < 2;
            if cost <= room {
                room -= cost;
                wave.push((k, under));
            }
        }
        out.push(wave);
    }
    if let Some(f) = first {
        out[0] = f.to_vec();
    }
    out.reverse();
    out
}

/// A line's length.
pub fn length(line: &[V2]) -> f32 {
    line.windows(2).map(|w| (w[1] - w[0]).len()).sum()
}

/// The place `way` along a line, and which way it goes there.
pub fn along(line: &[V2], way: f32) -> (V2, V2) {
    let mut left = way;
    for w in line.windows(2) {
        let d = w[1] - w[0];
        let l = d.len();
        if left <= l && l > 0.0 {
            return (w[0] + d * (left / l), d.unit());
        }
        left -= l;
    }
    let n = line.len();
    match n {
        0 => (V2::default(), v2(0.0, 1.0)),
        1 => (line[0], v2(0.0, 1.0)),
        _ => (line[n - 1], (line[n - 1] - line[n - 2]).unit()),
    }
}

/// How far `p` is from a line.
fn off(line: &[V2], p: V2) -> f32 {
    line.windows(2)
        .map(|w| {
            let d = w[1] - w[0];
            let k = ((p - w[0]).dot(d) / d.dot(d).max(1e-6)).clamp(0.0, 1.0);
            (w[0] + d * k - p).len()
        })
        .fold(f32::MAX, f32::min)
}

impl World {
    pub fn new(run: Run, pace: f32) -> World {
        let mut rng = Rng::new(run.seed ^ run.floor.wrapping_mul(7919));
        let rows = if run.floor.is_multiple_of(GREAT) {
            &ISLES[ARENA]
        } else if run.floor <= 4 {
            &ISLES[[0, 0, 0, 1, 2][run.floor as usize]]
        } else {
            &ISLES[1 + rng.below(ISLES.len() - 1)]
        };
        let isle = Isle::new(rows);
        let at = isle.nearest(v2(0.0, -4.0));
        let waves = waves(run.floor, &mut rng);
        let hint = match run.floor {
            1 => "DRAW A LINE THROUGH THEM",
            2 => "DRAW A RING AROUND IT",
            3 => "THE STAINS ARE UNDER THE PAGE: TURN IT",
            4 => "SPILT INK FILLS YOUR PEN",
            6 => "MOTHS GO THROUGH THE PAGE",
            f if f % GREAT == 0 => "SOMETHING GREAT STIRS",
            _ => "",
        };
        World {
            hero: Hero {
                at,
                face: 0.0,
                doing: Doing::Stand,
                t: 0.0,
                safe: 0.6,
                hurt: 0.0,
                line: Vec::new(),
                gone: 0.0,
                loops: Vec::new(),
                next: None,
                passing: Vec::new(),
                kills: 0,
                dodged: false,
            },
            run,
            isle,
            ink: 100.0,
            foes: Vec::new(),
            shots: Vec::new(),
            bits: Vec::new(),
            gifts: Vec::new(),
            pools: Vec::new(),
            pieces: Vec::new(),
            wet: (Vec::new(), 0.0),
            phase: Phase::Fight,
            phase_t: 0.0,
            time: 0.0,
            slow: 0.0,
            stop: 0.0,
            stale: false,
            turned: false,
            turn_wait: 0.0,
            word: (hint, -3.0),
            pace,
            dodges: 0,
            cut_out: 0,
            best_line: 0,
            waves,
            rng,
            ids: 0,
            hurt_here: false,
            asked: false,
        }
    }

    /// The next floor, once this one is left.
    pub fn next(&self) -> World {
        let mut run = self.run.clone();
        run.floor += 1;
        run.hp = run.hp.clamp(1, run.most_hp);
        World::new(run, self.pace)
    }

    pub fn left(&self) -> bool {
        self.phase == Phase::Leave && self.phase_t > 0.45
    }

    /// The knight is dead and has been for a moment.
    pub fn over(&self) -> bool {
        self.phase == Phase::Over && self.phase_t > 1.2
    }

    fn say(&mut self, s: &'static str) {
        self.word = (s, 0.0);
    }

    // The pen.

    pub fn cost(&self) -> f32 {
        COST * (1.0 - 0.18 * self.run.has(Boon::Nib) as f32)
    }

    /// The largest piece the knight can cut out.
    pub fn cap(&self) -> f32 {
        CAP + 5.0 * self.run.has(Boon::Shears) as f32
    }

    /// What was drawn, as the line the knight will run: from its feet, as far as the ink
    /// goes. It vaults over blocks.
    pub fn plan(&self, drawn: &[V2]) -> Vec<V2> {
        let from = match self.hero.doing {
            Doing::Run => self.hero.line.last().copied().unwrap_or(self.hero.at),
            _ => self.hero.at,
        };
        let mut out = vec![from];
        let ink = if self.phase == Phase::Choose {
            100.0
        } else {
            self.ink
        };
        let mut left = FREE.max(ink / self.cost());
        for &p in drawn {
            let mut a = out[out.len() - 1];
            // In short pieces, so that it ends where the ink does.
            while (p - a).len() > 0.05 && left > 0.0 {
                let d = p - a;
                let step = d.len().min(0.25).min(left);
                let b = a + d.unit() * step;
                left -= step;
                a = b;
                out.push(a);
                if out.len() > 600 {
                    return out;
                }
            }
        }
        out
    }

    /// The pieces a line would cut out.
    pub fn cuts(&self, line: &[V2]) -> Vec<Vec<V2>> {
        if self.phase != Phase::Fight {
            return Vec::new();
        }
        let mut l = loops(line);
        l.retain(|o| area(o) <= self.cap());
        l
    }

    fn start(&mut self, drawn: &[V2]) {
        let line = self.plan(drawn);
        let l = length(&line);
        if l < 0.15 {
            return;
        }
        if self.phase == Phase::Fight {
            self.ink = (self.ink - l * self.cost()).max(0.0);
        }
        let loops = self.cuts(&line);
        let h = &mut self.hero;
        h.loops = loops;
        h.line = line;
        h.gone = 0.0;
        h.doing = Doing::Run;
        h.t = 0.0;
        h.kills = 0;
        h.dodged = false;
        h.passing.clear();
    }

    fn drink(&mut self) {
        let at = self.hero.at;
        let more = 1.0 + 0.5 * self.run.has(Boon::Thirst) as f32;
        let mut got = 0.0;
        self.pools.retain(|p| {
            let on = (p.at - at).len() < p.size + 0.15;
            if on {
                got += 16.0 * p.size * more;
            }
            !on
        });
        if got > 0.0 {
            self.ink = (self.ink + got).min(100.0);
            self.stale = true;
        }
    }

    fn spill(&mut self, at: V2, size: f32) {
        if self.isle.at(at) != Square::Floor {
            return;
        }
        if self.pools.len() >= 24 {
            self.pools.remove(0);
        }
        self.pools.push(Pool {
            at,
            size,
            seed: self.rng.roll(),
        });
        self.stale = true;
    }

    fn turn_page(&mut self) {
        self.turn_wait = TURN_S / (1.0 + 0.6 * self.run.has(Boon::Leaf) as f32);
        self.turned = true;
        self.stale = true;
        self.isle.turn();
        let m = |p: &mut V2| p.x = -p.x;
        m(&mut self.hero.at);
        self.hero.face = -self.hero.face;
        self.hero.safe = self.hero.safe.max(0.35);
        self.hero.next = None;
        self.pools.iter_mut().for_each(|p| m(&mut p.at));
        self.gifts.iter_mut().for_each(|g| m(&mut g.at));
        self.bits.clear();
        // What was in the air stays on the other side.
        self.shots.clear();
        self.wet = (Vec::new(), 0.0);
        self.pieces.clear();
        for f in &mut self.foes {
            m(&mut f.at);
            m(&mut f.aim);
            m(&mut f.from);
            f.face = -f.face;
            f.y = 0.0;
            if f.mood == Mood::Fall {
                continue;
            }
            f.under = !f.under;
            f.comes = self.rng.range(7.0, 12.0);
            f.wait = self.rng.range(0.5, 1.4);
            f.set(Mood::Roam, 0.0);
        }
    }

    // Who comes.

    fn spawn(&mut self, kind: Kind, at: V2, under: bool) {
        // Past the tenth floor they grow faster than any blade.
        let f = self.run.floor as i32;
        let f = f + (f - 10).max(0);
        let hp = match kind {
            Kind::Blot => 1 + f / 6,
            Kind::Moth => 1 + f / 8,
            Kind::Lancer => 2 + f / 6,
            Kind::Bottle => 2 + f / 7,
            Kind::Block => 7 + f / 2,
            Kind::Great => 16 + 3 * (f - 5).max(0),
        };
        self.ids += 1;
        let side = if self.rng.below(2) == 0 { 1.0 } else { -1.0 };
        let mut foe = Foe {
            id: self.ids,
            kind,
            at,
            y: 0.0,
            face: (self.hero.at - at).angle(),
            hp,
            full: hp,
            mood: Mood::Rise,
            t: 0.0,
            lasts: 0.8,
            flash: 0.0,
            aim: at,
            under,
            comes: self.rng.range(8.0, 14.0),
            from: at,
            wait: self.rng.range(0.4, 1.4),
            side,
            hit: false,
            turn: 0,
        };
        foe.set(Mood::Rise, 0.8);
        self.foes.push(foe);
    }

    /// A foe that stands there, for a picture.
    pub fn pose(&mut self, kind: Kind, at: V2, face: f32) {
        self.spawn(kind, at, false);
        if let Some(f) = self.foes.last_mut() {
            f.set(Mood::Roam, 0.0);
            f.face = face;
        }
    }

    fn send_wave(&mut self) {
        let Some(wave) = self.waves.pop() else {
            return;
        };
        for (kind, under) in wave {
            if kind == Kind::Great {
                let at = self.isle.nearest(v2(0.0, 2.5));
                self.spawn(kind, at, under);
                self.say("THE GREAT BLOT");
                continue;
            }
            // Somewhere free, not on top of the knight or of another.
            let mut best = (f32::MIN, V2::default());
            for _ in 0..12 {
                let p = v2(self.rng.range(-4.5, 4.5), self.rng.range(-6.0, 6.0));
                let p = self.isle.nearest(p);
                let near = self
                    .foes
                    .iter()
                    .map(|f| (f.at - p).len())
                    .fold(9.0, f32::min);
                let far = (p - self.hero.at).len();
                let score = near.min(2.0) + far.min(4.5);
                if score > best.0 {
                    best = (score, p);
                }
            }
            self.spawn(kind, best.1, under);
        }
    }

    /// One step of [`DT`].
    pub fn step(&mut self, w: &Want) {
        // What was drawn is never lost, also while the game stands still.
        if let Some(l) = &w.line {
            self.hero.next = Some(l.clone());
        }
        self.asked |= w.turn;
        if self.stop > 0.0 {
            self.stop -= DT;
            return;
        }
        let dt = if w.pen && self.phase == Phase::Fight {
            self.ink = (self.ink - DRIP * DT).max(0.0);
            DT * PEN
        } else {
            DT
        };
        self.time += dt;
        self.phase_t += dt;
        self.word.1 += dt;
        self.slow = (self.slow - dt).max(0.0);
        self.turn_wait = (self.turn_wait - dt).max(0.0);
        self.wet.1 = (self.wet.1 - dt).max(0.0);
        for p in &mut self.pieces {
            p.1 += dt;
        }
        self.pieces.retain(|p| p.1 < 0.7);
        if self.phase == Phase::Fight {
            let k = 1.0 + 0.35 * self.run.has(Boon::Well) as f32;
            self.ink = (self.ink + REFILL * k * dt).min(100.0);
        }
        self.step_hero(dt);
        let foe_dt = dt * self.pace * if self.slow > 0.0 { 0.35 } else { 1.0 };
        self.step_foes(foe_dt);
        self.step_shots(foe_dt);
        self.bits.retain_mut(|b| {
            b.vy -= 16.0 * dt;
            b.y += b.vy * dt;
            b.at = b.at + b.go * dt;
            b.y > 0.0
        });
        match self.phase {
            Phase::Fight => {
                if self.phase_t > 0.5 && !self.foes.iter().any(|f| f.alive()) {
                    if !self.waves.is_empty() {
                        self.send_wave();
                    } else if self.hero.doing == Doing::Stand {
                        self.clear();
                    }
                }
            }
            Phase::Choose => {
                let near = self.near_gift().map(|g| g.boon);
                let still = self.hero.doing == Doing::Stand;
                if let (Some(b), true) = (near, still && self.phase_t > 0.5) {
                    self.run.take(b);
                    self.say(b.name());
                    self.phase = Phase::Leave;
                    self.phase_t = 0.0;
                }
            }
            _ => {}
        }
    }

    fn clear(&mut self) {
        self.phase = Phase::Choose;
        self.phase_t = 0.0;
        self.shots.clear();
        self.hero.next = None;
        self.run.score += 50 * self.run.floor;
        if self.hurt_here {
            self.say("CLEARED: DRAW A LINE TO A GIFT");
        } else {
            self.run.score += 100;
            self.say("UNTOUCHED! DRAW A LINE TO A GIFT");
        }
        let mut free: Vec<Boon> = BOONS
            .into_iter()
            .filter(|b| *b != Boon::Mend && self.run.has(*b) < b.most())
            .collect();
        let mut three = Vec::new();
        if self.run.hp < self.run.most_hp || free.is_empty() {
            three.push(Boon::Mend);
        }
        while three.len() < 3 && !free.is_empty() {
            three.push(free.swap_remove(self.rng.below(free.len())));
        }
        // They bring their own floor if there is none left, so any place will do; but not
        // where the knight stands.
        let mut z = 1.5;
        if (self.hero.at.z - z).abs() < 1.6 {
            z = if self.hero.at.z > z { -1.5 } else { 4.5 };
        }
        for (i, boon) in three.into_iter().enumerate() {
            let at = v2((i as f32 - 1.0) * 3.0, z);
            self.gifts.push(Gift { at, boon });
        }
    }

    /// The gift the knight stands at.
    pub fn near_gift(&self) -> Option<&Gift> {
        self.gifts
            .iter()
            .find(|g| (g.at - self.hero.at).len() < 0.95)
    }

    // The knight.

    fn step_hero(&mut self, dt: f32) {
        let h = &mut self.hero;
        h.t += dt;
        h.safe = (h.safe - dt).max(0.0);
        h.hurt = (h.hurt - dt).max(0.0);
        match h.doing {
            Doing::Dead => {}
            Doing::Fall => {
                if h.t > FALL_S {
                    h.at = self.isle.nearest(h.at);
                    h.doing = Doing::Stand;
                    h.t = 0.0;
                    self.wound(true);
                }
            }
            Doing::Stand => {
                if self.asked && self.turn_wait <= 0.0 && self.phase == Phase::Fight {
                    self.asked = false;
                    self.turn_page();
                } else if self.phase != Phase::Leave {
                    if let Some(l) = self.hero.next.take() {
                        self.start(&l);
                    }
                }
                // A page asked for too soon is not turned later, by surprise.
                if self.turn_wait > 0.4 {
                    self.asked = false;
                }
            }
            Doing::Run => {
                let all = length(&self.hero.line);
                let end = (self.hero.gone + RUN * dt).min(all);
                while self.hero.gone < end {
                    self.hero.gone = (self.hero.gone + 0.2).min(end);
                    let (p, d) = along(&self.hero.line, self.hero.gone);
                    self.hero.at = p;
                    if d.len() > 0.5 {
                        self.hero.face = d.angle();
                    }
                    self.drink();
                    self.pass();
                }
                if self.hero.gone >= all - 0.001 {
                    self.arrive();
                }
            }
        }
    }

    /// Cut whoever the knight is passing, once a pass.
    fn pass(&mut self) {
        let at = self.hero.at;
        let bleed = self.run.has(Boon::Bleed) > 0;
        let harm = 1 + self.run.has(Boon::Edge) as i32;
        let mut hits = Vec::new();
        for f in &self.foes {
            let on = f.alive()
                && (!f.under || bleed)
                && !(f.mood == Mood::Rise && f.part() < 0.4)
                && f.y < 1.6
                && (f.at - at).len() < f.r() + NEAR;
            let was = self.hero.passing.contains(&f.id);
            if on && !was {
                hits.push(f.id);
                self.hero.passing.push(f.id);
            } else if !on && was {
                self.hero.passing.retain(|i| *i != f.id);
            }
        }
        for id in hits {
            self.hit(id, harm);
        }
        // Drops that come low are cut too.
        let before = self.shots.len();
        self.shots.retain(|s| match s {
            Shot::Drop { from, to, t, lasts } => {
                let k = t / lasts;
                k < 0.5 || (*from + (*to - *from) * k - at).len() > 0.8
            }
            _ => true,
        });
        let n = (before - self.shots.len()) as u32;
        self.run.score += 5 * n;
        self.ink = (self.ink + 5.0 * n as f32).min(100.0);
    }

    /// The end of the line: pieces fall, and the knight is somewhere or nowhere.
    fn arrive(&mut self) {
        self.hero.doing = Doing::Stand;
        self.hero.t = 0.0;
        self.hero.safe = self.hero.safe.max(0.12);
        let mut caught = 0;
        for o in std::mem::take(&mut self.hero.loops) {
            if !self.isle.cut(&o) {
                // Too little would be left: it only tears under them.
                self.say("THE PAPER ONLY TEARS");
                let torn: Vec<u32> = self
                    .foes
                    .iter()
                    .filter(|f| f.alive() && f.kind != Kind::Moth && inside(&o, f.at))
                    .map(|f| f.id)
                    .collect();
                for id in torn {
                    self.hit(id, 8);
                }
                continue;
            }
            self.stale = true;
            self.pools.retain(|p| !inside(&o, p.at));
            let gone: Vec<u32> = self
                .foes
                .iter()
                .filter(|f| f.alive() && f.kind != Kind::Moth && f.y < 0.5 && inside(&o, f.at))
                .map(|f| f.id)
                .collect();
            caught += gone.len() as u32;
            for id in gone {
                self.drop_out(id);
            }
            self.pieces.push((o, 0.0));
        }
        if caught > 0 {
            self.cut_out += caught;
            self.stop = 0.1;
            self.say(if caught > 1 {
                "CUT OUT, ALL OF THEM!"
            } else {
                "CUT OUT!"
            });
        }
        let kills = self.hero.kills;
        self.best_line = self.best_line.max(kills);
        if caught == 0 && kills > 1 {
            self.say(match kills {
                2 => "TWO IN ONE LINE",
                3 => "THREE IN ONE LINE!",
                _ => "WHAT A LINE!",
            });
        }
        let wet = self.run.has(Boon::Wet);
        if wet > 0 {
            let line = std::mem::take(&mut self.hero.line);
            self.wet = (line, 1.5 + wet as f32);
        }
        // Beside the hole it has cut there is always a foothold; into any other it falls.
        if self.isle.at(self.hero.at) != Square::Floor && self.phase == Phase::Fight {
            let near = self.isle.foothold(self.hero.at);
            let d = near - self.hero.at;
            let cut = self
                .pieces
                .iter()
                .any(|p| p.1 == 0.0 && inside(&p.0, self.hero.at));
            if d.len() < 0.6 || cut || self.isle.at(self.hero.at) == Square::Block {
                self.hero.at = near + d.unit() * 0.25;
                if self.isle.at(self.hero.at) != Square::Floor {
                    self.hero.at = near;
                }
            } else {
                self.hero.doing = Doing::Fall;
                self.hero.safe = FALL_S + 1.0;
                self.hero.next = None;
            }
        }
    }

    /// The floor under foe `id` is gone.
    fn drop_out(&mut self, id: u32) {
        let Some(i) = self.foes.iter().position(|f| f.id == id) else {
            return;
        };
        if self.foes[i].kind == Kind::Great {
            // It climbs out again somewhere, the worse for it.
            let at = self.foes[i].at;
            let f = &mut self.foes[i];
            f.hp -= 6;
            f.flash = 0.13;
            if f.hp <= 0 {
                let f = self.foes.remove(i);
                self.dies(&f);
                return;
            }
            let to = self.isle.nearest(at);
            let f = &mut self.foes[i];
            f.at = to;
            f.y = 0.0;
            f.set(Mood::Rise, 1.3);
            return;
        }
        self.foes[i].set(Mood::Fall, 0.8);
        let f = self.foes[i].clone();
        self.hero.kills += 1;
        self.dies(&f);
    }

    /// A line crosses foe `id`.
    fn hit(&mut self, id: u32, harm: i32) {
        let Some(i) = self.foes.iter().position(|f| f.id == id) else {
            return;
        };
        self.stop = self.stop.max(0.03);
        let f = &mut self.foes[i];
        f.hp -= harm;
        f.flash = 0.13;
        if f.hp <= 0 {
            let f = self.foes.remove(i);
            self.hero.kills += 1;
            self.dies(&f);
            return;
        }
        match f.kind {
            Kind::Great | Kind::Block => {}
            _ => {
                f.y = 0.0;
                f.set(Mood::Reel, 0.6);
            }
        }
    }

    fn dies(&mut self, f: &Foe) {
        // The second in a line is worth twice, the third three times.
        self.run.score += f.worth() * self.hero.kills.clamp(1, 9);
        self.run.kills += 1;
        if f.mood == Mood::Fall {
            return;
        }
        let r = f.r();
        let (bits, spill) = match f.kind {
            Kind::Great => (18, 1.7),
            Kind::Bottle => (8, 1.1),
            Kind::Moth => (4, 0.35),
            Kind::Block => (6, 0.6),
            _ => (6, 0.6),
        };
        self.spill(f.at, spill);
        for _ in 0..bits {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            self.bits.push(Bit {
                at: f.at,
                y: f.y + r,
                size: self.rng.range(0.1, 0.2) * (0.7 + r * 0.6),
                go: V2::at_angle(a) * self.rng.range(1.0, 3.5),
                vy: self.rng.range(2.5, 6.0),
            });
        }
        if f.kind == Kind::Great {
            self.stop = 0.3;
            self.slow = 1.0;
        }
    }

    /// A blow lands where the knight is.
    fn blow(&mut self) {
        if self.phase != Phase::Fight || matches!(self.hero.doing, Doing::Dead | Doing::Fall) {
            return;
        }
        if self.hero.doing == Doing::Run {
            if !self.hero.dodged {
                self.hero.dodged = true;
                self.dodges += 1;
                self.slow = 1.1;
                self.ink = (self.ink + 15.0).min(100.0);
                self.run.score += 15;
                self.say("CLOSE!");
            }
            return;
        }
        if self.hero.safe <= 0.0 {
            self.wound(false);
        }
    }

    fn wound(&mut self, fell: bool) {
        if self.phase != Phase::Fight {
            return;
        }
        self.run.hp -= 1;
        self.hurt_here = true;
        let h = &mut self.hero;
        h.hurt = 0.4;
        h.safe = 1.5;
        if !fell {
            self.stop = 0.12;
        }
        if self.run.hp <= 0 {
            self.run.hp = 0;
            h.doing = Doing::Dead;
            h.t = 0.0;
            self.phase = Phase::Over;
            self.phase_t = 0.0;
        }
    }

    // The others.

    fn step_foes(&mut self, dt: f32) {
        let hero = self.hero.at;
        // Only so many strike at once.
        let floor = self.run.floor as f32;
        let most = 2 + (self.run.floor as usize) / 3;
        let eager = (0.9 - 0.05 * floor).max(0.2);
        let quick = (1.0 + 0.03 * floor).min(1.7);
        let mut busy = self
            .foes
            .iter()
            .filter(|f| matches!(f.mood, Mood::Warn | Mood::Strike))
            .count();
        let fighting = self.phase == Phase::Fight;
        let mut blows = 0;
        let mut calls = Vec::new();
        let mut fallen = Vec::new();
        let mut burnt = Vec::new();
        for i in 0..self.foes.len() {
            let isle = &self.isle;
            let mut f = self.foes[i].clone();
            f.t += dt;
            f.flash = (f.flash - DT).max(0.0);
            f.wait -= dt;
            let to = hero - f.at;
            let d = to.len();
            let great = f.kind == Kind::Great;
            let flies = f.kind == Kind::Moth;
            let angry = great && f.hp * 2 < f.full;
            if f.under && f.mood != Mood::Fall {
                // Under the page: it wanders, and looks for a way through.
                let go = V2::at_angle(f.face);
                let next = isle.slide(f.at, go * (0.8 * dt), 0.4, true);
                if (next - f.at).len() < 0.3 * dt || self.rng.below(200) == 0 {
                    f.face += 2.1 * f.side;
                }
                f.at = next;
                f.comes -= dt;
                // Not right under the knight's feet.
                if f.comes <= 0.0 && fighting && d > 1.8 && isle.at(f.at) == Square::Floor {
                    f.under = false;
                    f.wait = f.wait.max(0.5);
                    f.set(Mood::Rise, 0.9);
                }
                self.foes[i] = f;
                continue;
            }
            match f.mood {
                Mood::Rise => {
                    if f.t >= f.lasts {
                        f.set(Mood::Roam, 0.0);
                    }
                }
                Mood::Roam => {
                    f.face += turn(f.face, to.angle()) * (6.0 * dt).min(1.0);
                    let (speed, near, far) = match f.kind {
                        Kind::Blot => (2.0, 1.8, 2.8),
                        Kind::Lancer => (1.9, 3.2, 5.0),
                        Kind::Bottle => (1.4, 4.0, 6.5),
                        Kind::Block => (1.2, 0.0, 1.4),
                        Kind::Moth => (2.6, 2.0, 3.4),
                        Kind::Great => (1.4, 1.5, 3.0),
                    };
                    let mut go = if flies && d > far {
                        to.unit()
                    } else if !flies && (d > far || !isle.clear(f.at, hero)) {
                        isle.way(f.at, hero)
                    } else if d < near {
                        to.unit() * -0.8
                    } else {
                        v2(to.z, -to.x).unit() * (0.55 * f.side)
                    };
                    // Apart from one another.
                    for (j, o) in self.foes.iter().enumerate() {
                        let away = f.at - o.at;
                        let gap = away.len() - f.r() - o.r();
                        if j != i && !o.under && gap < 0.4 {
                            go = go + away.unit() * (0.5 - gap).min(1.0);
                        }
                    }
                    let hop = matches!(f.kind, Kind::Blot | Kind::Great);
                    // A hop: on the way for two thirds of it, then flat for a moment.
                    let beat = if great { 0.75 } else { 0.5 };
                    let k = (f.t / beat).fract();
                    let (run, y) = if hop {
                        let air = (k / 0.66).min(1.0);
                        let high = if great { 0.7 } else { 0.45 };
                        (
                            if k < 0.66 { 1.5 } else { 0.0 },
                            high * 4.0 * air * (1.0 - air),
                        )
                    } else {
                        (1.0, if flies { 1.0 } else { 0.0 })
                    };
                    f.y = y.max(0.0);
                    let by = go * (speed * run * quick * dt);
                    let next = if flies {
                        let p = f.at + by;
                        v2(p.x.clamp(-5.0, 5.0), p.z.clamp(-6.5, 6.5))
                    } else {
                        isle.slide(f.at, by, f.r().min(0.45), true)
                    };
                    if (next - f.at).len() < by.len() * 0.2 && run > 0.0 {
                        f.side = -f.side;
                    }
                    f.at = next;
                    let in_reach = match f.kind {
                        Kind::Blot => d < 3.8,
                        Kind::Lancer => d < 6.0,
                        Kind::Bottle => d < 8.0,
                        Kind::Block => d < 1.8,
                        Kind::Moth => d < 4.5,
                        Kind::Great => true,
                    };
                    let down = f.y < 0.06 || flies;
                    if fighting && in_reach && f.wait <= 0.0 && down && (busy < most || great) {
                        busy += 1;
                        if !flies {
                            f.y = 0.0;
                        }
                        f.from = f.at;
                        f.turn += 1;
                        let warn = match f.kind {
                            Kind::Lancer | Kind::Block => 0.95,
                            Kind::Great if angry => 0.8,
                            Kind::Great => 1.0,
                            _ => WARN,
                        };
                        f.set(Mood::Warn, warn);
                        f.aim = match f.kind {
                            Kind::Lancer => to.unit(),
                            Kind::Block => f.at + to.unit() * 0.9,
                            _ => f.at + to.unit() * d.min(if great { 6.5 } else { 4.6 }),
                        };
                        if hop && isle.at(f.aim) != Square::Floor {
                            f.aim = isle.nearest(f.aim);
                        }
                    }
                }
                Mood::Warn => {
                    // The lance follows for the first half of the warning.
                    if f.kind == Kind::Lancer && f.t < f.lasts * 0.45 {
                        f.aim = to.unit();
                    }
                    let look = match f.kind {
                        Kind::Lancer => f.aim,
                        _ => f.aim - f.at,
                    };
                    if look.len() > 0.05 {
                        f.face += turn(f.face, look.angle()) * (12.0 * dt).min(1.0);
                    }
                    if f.t >= f.lasts {
                        let lasts = match f.kind {
                            Kind::Blot => 0.42,
                            Kind::Moth => 0.3,
                            Kind::Lancer => CHARGE / 12.0,
                            Kind::Bottle => 0.25,
                            Kind::Block => 0.16,
                            Kind::Great => 0.55,
                        };
                        f.set(Mood::Strike, lasts);
                    }
                }
                Mood::Strike => match f.kind {
                    Kind::Blot | Kind::Great | Kind::Moth => {
                        let k = f.part();
                        f.at = f.from + (f.aim - f.from) * k;
                        f.y = match f.kind {
                            Kind::Great => 12.0 * k * (1.0 - k),
                            Kind::Moth => 1.0 - k,
                            _ => 6.8 * k * (1.0 - k),
                        };
                        if f.t >= f.lasts {
                            f.at = f.aim;
                            f.y = 0.0;
                            let r = match f.kind {
                                Kind::Great => GREAT_R,
                                Kind::Moth => DIVE_R,
                                _ => LEAP_R,
                            };
                            if (hero - f.at).len() < r + HERO_R * 0.5 {
                                blows += 1;
                            }
                            f.set(
                                Mood::Rest,
                                match (great, angry) {
                                    (true, true) => 0.9,
                                    (true, false) => 1.4,
                                    _ => 0.8,
                                },
                            );
                            if flies {
                                // Through the page.
                                f.under = true;
                                f.comes = 3.5;
                                f.set(Mood::Roam, 0.0);
                            }
                            if great {
                                calls.push((f.at, f.turn, angry));
                            } else if !flies && isle.at(f.at) == Square::Void {
                                f.set(Mood::Fall, 0.8);
                                fallen.push(f.clone());
                            }
                        }
                    }
                    Kind::Lancer => {
                        let by = f.aim * (12.0 * dt);
                        let next = isle.slide(f.at, by, 0.3, false);
                        let stuck = (next - f.at).len() < by.len() * 0.5;
                        f.at = next;
                        if !f.hit && (hero - f.at).len() < 0.45 + HERO_R {
                            f.hit = true;
                            blows += 1;
                        }
                        if isle.at(f.at) == Square::Void {
                            f.set(Mood::Fall, 0.8);
                            fallen.push(f.clone());
                        } else if f.t >= f.lasts || stuck {
                            f.set(Mood::Rest, if stuck { 1.6 } else { 1.0 });
                        }
                    }
                    Kind::Bottle => {
                        if !f.hit {
                            f.hit = true;
                            let lasts = 0.6 + (f.aim - f.at).len() * 0.07;
                            self.shots.push(Shot::Drop {
                                from: f.at,
                                to: f.aim,
                                t: 0.0,
                                lasts,
                            });
                            if self.run.floor > 6 {
                                let side = v2(to.z, -to.x).unit() * (1.8 * f.side);
                                self.shots.push(Shot::Drop {
                                    from: f.at,
                                    to: f.aim + side,
                                    t: 0.0,
                                    lasts: lasts + 0.2,
                                });
                            }
                        }
                        if f.t >= f.lasts {
                            f.set(Mood::Rest, 1.0);
                        }
                    }
                    Kind::Block => {
                        if f.t >= f.lasts {
                            if (hero - f.aim).len() < SLAM_R + HERO_R * 0.5 {
                                blows += 1;
                            }
                            f.set(Mood::Rest, 1.3);
                        }
                    }
                },
                Mood::Rest => {
                    if f.t >= f.lasts {
                        f.wait = self.rng.range(0.5, 1.5) * eager * if angry { 0.4 } else { 1.0 };
                        f.set(Mood::Roam, 0.0);
                    }
                }
                Mood::Reel => {
                    if f.t >= f.lasts {
                        f.wait = f.wait.max(0.35);
                        f.set(Mood::Roam, 0.0);
                    }
                }
                Mood::Fall => {}
            }
            // One that stands over nothing falls (a hole cut under its leap).
            let stands = matches!(f.mood, Mood::Roam | Mood::Rest | Mood::Reel | Mood::Warn);
            if stands && !flies && !great && f.y < 0.05 && self.isle.at(f.at) == Square::Void {
                f.set(Mood::Fall, 0.8);
                fallen.push(f.clone());
            }
            // A wet line burns whoever steps on it, once in a while.
            if self.wet.1 > 0.0 && f.flash <= 0.0 && f.y < 0.1 && stands && f.mood != Mood::Reel {
                let on = off(&self.wet.0, f.at) < f.r() * 0.7;
                if on {
                    burnt.push(f.id);
                }
            }
            self.foes[i] = f;
        }
        for f in fallen {
            self.cut_out += 1;
            self.say("OVER THE EDGE!");
            self.dies(&f);
        }
        self.foes.retain(|f| f.mood != Mood::Fall || f.t < f.lasts);
        for id in burnt {
            self.hit(id, 1);
            // Those that do not reel are not burnt at every step.
            if let Some(f) = self.foes.iter_mut().find(|f| f.id == id) {
                f.flash = 0.5;
            }
        }
        for _ in 0..blows {
            self.blow();
        }
        for (at, n, angry) in calls {
            self.great_lands(at, n, angry);
        }
    }

    /// What the great blot does when it comes down: a ring, or a rain, or help.
    fn great_lands(&mut self, at: V2, n: u32, angry: bool) {
        self.spill(at, 0.8);
        let ring = |at| Shot::Ring {
            at,
            r: 1.4,
            most: 9.0,
            hit: false,
        };
        match n % 3 {
            1 => self.shots.push(ring(at)),
            2 => {
                let drops = if angry { 7 } else { 5 };
                let off = self.rng.range(0.0, 1.0);
                for k in 0..drops {
                    let a = (k as f32 + off) * std::f32::consts::TAU / drops as f32;
                    let to = at + V2::at_angle(a) * self.rng.range(2.4, 4.0);
                    self.shots.push(Shot::Drop {
                        from: at,
                        to,
                        t: 0.0,
                        lasts: 1.0 + 0.06 * k as f32,
                    });
                }
            }
            _ => {
                if angry {
                    self.shots.push(ring(at));
                }
                let helpers = self.foes.iter().filter(|f| f.alive()).count();
                for k in helpers..3 {
                    let p = at + v2(if k == 1 { 2.2 } else { -2.2 }, -0.6);
                    let p = self.isle.nearest(p);
                    self.spawn(Kind::Blot, p, k == 2);
                }
            }
        }
    }

    fn step_shots(&mut self, dt: f32) {
        let hero = self.hero.at;
        let mut blows = 0;
        let mut spills = Vec::new();
        self.shots.retain_mut(|s| match s {
            Shot::Drop { to, t, lasts, .. } => {
                *t += dt;
                if *t < *lasts {
                    return true;
                }
                if (hero - *to).len() < DROP_R + HERO_R * 0.5 {
                    blows += 1;
                }
                spills.push(*to);
                false
            }
            Shot::Ring { at, r, most, hit } => {
                *r += 4.8 * dt;
                if !*hit && ((hero - *at).len() - *r).abs() < 0.28 {
                    *hit = true;
                    blows += 1;
                }
                *r < *most
            }
        });
        for at in spills {
            self.spill(at, 0.4);
        }
        for _ in 0..blows {
            self.blow();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> World {
        let mut w = World::new(Run::new(1), 1.0);
        w.waves = vec![vec![]];
        w.hero.at = V2::default();
        w.hero.safe = 0.0;
        w
    }

    fn put(w: &mut World, kind: Kind, at: V2) -> u32 {
        w.spawn(kind, at, false);
        let f = w.foes.last_mut().unwrap();
        f.set(Mood::Rest, 99.0);
        f.id
    }

    fn rest(w: &mut World, steps: usize) {
        for _ in 0..steps {
            w.step(&Want::default());
        }
    }

    fn draw(w: &mut World, line: &[V2]) {
        w.step(&Want {
            line: Some(line.to_vec()),
            ..Want::default()
        });
        rest(w, 80);
    }

    fn ring(at: V2, r: f32) -> Vec<V2> {
        (0..=20)
            .map(|k| at + V2::at_angle(k as f32 / 20.0 * std::f32::consts::TAU) * r)
            .collect()
    }

    #[test]
    fn the_knight_runs_the_line_and_cuts_whom_it_crosses() {
        let mut w = empty();
        put(&mut w, Kind::Blot, v2(1.5, 0.0));
        put(&mut w, Kind::Blot, v2(3.0, 0.5));
        let far = put(&mut w, Kind::Blot, v2(-3.0, 0.0));
        draw(&mut w, &[v2(4.0, 0.6)]);
        assert_eq!(w.foes.iter().map(|f| f.id).collect::<Vec<_>>(), [far]);
        assert!((w.hero.at - v2(4.0, 0.6)).len() < 0.06);
        assert_eq!(w.best_line, 2);
        assert_eq!(w.run.score, 10 + 20, "the second is worth twice");
    }

    #[test]
    fn crossing_a_foe_three_times_cuts_it_three_times() {
        let mut w = empty();
        put(&mut w, Kind::Block, v2(2.0, 0.0));
        let full = w.foes[0].hp;
        draw(&mut w, &[v2(4.0, 0.0), v2(0.0, 0.3), v2(4.0, 0.6)]);
        assert_eq!(w.foes[0].hp, full - 3);
    }

    #[test]
    fn a_loop_cuts_the_floor_from_under_a_block_and_not_from_under_the_knight() {
        let mut w = empty();
        put(&mut w, Kind::Block, v2(1.5, 1.5));
        // The knight starts on the ring, and would end on its rim.
        w.hero.at = v2(1.5, 2.8);
        draw(&mut w, &ring(v2(1.5, 1.5), 1.3));
        assert!(w.foes.is_empty());
        assert_eq!((w.cut_out, w.run.hp), (1, 5));
        assert_eq!(w.isle.at(v2(1.5, 1.5)), Square::Void);
        assert_eq!(w.isle.at(w.hero.at), Square::Floor);
    }

    #[test]
    fn a_line_that_ends_in_the_dark_costs_a_heart() {
        let mut w = empty();
        put(&mut w, Kind::Bottle, v2(-4.0, 0.0));
        draw(&mut w, &[v2(7.0, 0.0)]);
        assert_eq!(w.run.hp, 4);
        assert_eq!(w.isle.at(w.hero.at), Square::Floor);
    }

    #[test]
    fn time_all_but_stands_still_while_the_pen_is_down_and_the_pen_drips() {
        let mut w = empty();
        put(&mut w, Kind::Blot, v2(3.0, 0.0));
        let (t, ink) = (w.time, w.ink);
        for _ in 0..50 {
            w.step(&Want {
                pen: true,
                ..Want::default()
            });
        }
        assert!(w.time - t < 0.1);
        assert!(w.ink < ink - 5.0);
    }

    #[test]
    fn a_line_goes_as_far_as_the_ink_and_a_step_is_always_free() {
        let mut w = empty();
        w.ink = 40.0;
        let l = length(&w.plan(&[v2(4.0, 0.0), v2(-4.0, 0.0), v2(4.0, 0.0)]));
        assert!((l - 40.0 / COST).abs() < 0.1, "{l}");
        w.ink = 0.0;
        let l = length(&w.plan(&[v2(4.0, 0.0)]));
        assert!((l - FREE).abs() < 0.1, "{l}");
    }

    #[test]
    fn turning_the_page_puts_them_under_it_and_they_come_through() {
        let mut w = empty();
        put(&mut w, Kind::Blot, v2(3.0, 1.0));
        w.spawn(Kind::Blot, v2(-2.0, 4.0), true);
        w.step(&Want {
            turn: true,
            ..Want::default()
        });
        assert!(w.turned);
        assert!(w.foes[0].under && !w.foes[1].under);
        assert!(
            (w.foes[0].at - v2(-3.0, 1.0)).len() < 0.1,
            "the back of a sheet is its mirror"
        );
        // One under the page is neither cut nor does it strike.
        let hp = w.foes[0].hp;
        let at = w.foes[0].at;
        draw(&mut w, &[at]);
        assert_eq!(w.foes.iter().find(|f| f.under).unwrap().hp, hp);
        w.hero.at = v2(4.0, -5.0);
        w.run.hp = 99;
        rest(&mut w, 800);
        assert!(w.foes.iter().all(|f| !f.under));
    }

    #[test]
    fn a_cut_takes_those_under_the_page_too() {
        let mut w = empty();
        put(&mut w, Kind::Blot, v2(-4.0, -5.0));
        w.spawn(Kind::Lancer, v2(1.5, 1.5), true);
        w.hero.at = v2(1.5, 2.8);
        draw(&mut w, &ring(v2(1.5, 1.5), 1.3));
        assert_eq!(w.foes.len(), 1);
    }

    #[test]
    fn spilt_ink_is_drunk_by_a_line_through_it() {
        let mut w = empty();
        put(&mut w, Kind::Blot, v2(-4.0, 0.0));
        w.spill(v2(2.0, 0.0), 1.0);
        w.ink = 30.0;
        w.step(&Want {
            line: Some(vec![v2(3.0, 0.0)]),
            ..Want::default()
        });
        rest(&mut w, 10);
        assert!(w.pools.is_empty());
        assert!(w.ink > 30.0, "{}", w.ink);
    }

    #[test]
    fn with_every_gift_taken_there_is_still_one_to_go_on_by() {
        let mut w = empty();
        w.waves.clear();
        w.run.boons = [255; BOONS.len()];
        rest(&mut w, 60);
        assert_eq!(w.gifts.len(), 1);
    }

    #[test]
    fn a_line_run_through_a_blow_slows_the_foes() {
        let mut w = empty();
        put(&mut w, Kind::Bottle, v2(-4.0, 0.0));
        w.hero.next = Some(vec![v2(3.0, 0.0)]);
        rest(&mut w, 1);
        w.blow();
        assert_eq!((w.run.hp, w.dodges), (5, 1));
        assert!(w.slow > 1.0);
        rest(&mut w, 30);
        w.blow();
        assert_eq!(w.run.hp, 4);
    }

    #[test]
    fn every_blow_is_announced() {
        for seed in 0..8 {
            let mut run = Run::new(seed);
            run.floor = 4 + seed;
            run.most_hp = 999;
            run.hp = 999;
            let mut w = World::new(run, 1.0);
            let mut warned: Vec<(u32, f32)> = Vec::new();
            for _ in 0..3000 {
                w.step(&Want::default());
                for f in &w.foes {
                    if f.mood == Mood::Warn {
                        warned.retain(|x| x.0 != f.id);
                        warned.push((f.id, f.t));
                    } else if f.mood == Mood::Strike {
                        let t = warned.iter().find(|x| x.0 == f.id).map_or(0.0, |x| x.1);
                        assert!(t >= WARN - 0.05, "{:?} after {t}", f.kind);
                    }
                }
            }
            assert!(w.run.hp < 999, "standing still is safe on {}", w.run.floor);
        }
    }

    #[test]
    fn a_cleared_floor_gives_three_gifts_and_one_leads_on() {
        for at in [
            v2(0.0, 0.0),
            v2(0.0, 1.5),
            v2(-3.0, 3.0),
            v2(3.0, -1.5),
            v2(0.0, 4.5),
        ] {
            let mut w = empty();
            w.waves.clear();
            w.run.hp = 2;
            w.hero.at = at;
            rest(&mut w, 60);
            assert_eq!(w.phase, Phase::Choose, "none is taken by standing there");
            assert_eq!(w.gifts.len(), 3);
            assert_eq!(w.gifts[0].boon, Boon::Mend);
            let to = w.gifts[0].at;
            draw(&mut w, &[to]);
            assert!(w.left());
            let n = w.next();
            assert_eq!((n.run.floor, n.run.hp), (2, 4));
        }
    }
}
