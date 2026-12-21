//! The game: a knight of ink with a blade, islands in the dark, and what lives on them.
//!
//! Nothing here knows of the panel, but its rules are made for one that shows a thing
//! an eighth of a second after it happens:
//!
//! - **Every blow is announced**, by at least [`WARN`] seconds, with a mark on the floor
//!   where it will land. Nothing hurts by touch alone.
//! - **A button pressed early counts** ([`EARLY`]): it is done as soon as it can be.
//!   Holding SLASH goes on slashing.
//! - **The blade finds its foe**: a slash turns to the nearest one in reach and steps up.
//! - **A hit stops the game for a moment**, which lets the panel catch up with it, and a
//!   dash through a blow slows the foes down for a second.

use crate::isle::{Isle, Square, ARENA, ISLES};
use crate::math::{turn, v2, Rng, V2};

/// One step of the game (s).
pub const DT: f32 = 0.02;
/// The shortest warning before a blow (s), at the game's own pace.
pub const WARN: f32 = 0.6;
/// How early a button may be pressed (s).
pub const EARLY: f32 = 0.28;
/// A great blot waits on every fifth floor.
pub const GREAT: u32 = 5;

pub const HERO_R: f32 = 0.3;
const SPEED: f32 = 4.4;
const DASH_S: f32 = 0.2;
const DASH_SPEED: f32 = 15.0;
const DASH_WAIT: f32 = 0.55;
const SLASH_S: f32 = 0.27;
const SLASH_HIT: f32 = 0.06;
const REACH: f32 = 1.55;
const COMBO_S: f32 = 2.6;
pub const BURST_R: f32 = 3.6;
const FALL_S: f32 = 0.7;

/// What can be chosen when a floor is cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boon {
    Mend,
    Heart,
    Edge,
    Reach,
    Swift,
    Twin,
    Wake,
    Wave,
    Well,
    Thirst,
}

pub const BOONS: [Boon; 10] = [
    Boon::Mend,
    Boon::Heart,
    Boon::Edge,
    Boon::Reach,
    Boon::Swift,
    Boon::Twin,
    Boon::Wake,
    Boon::Wave,
    Boon::Well,
    Boon::Thirst,
];

impl Boon {
    pub fn name(self) -> &'static str {
        match self {
            Boon::Mend => "MEND",
            Boon::Heart => "HEART",
            Boon::Edge => "KEEN EDGE",
            Boon::Reach => "LONG BLADE",
            Boon::Swift => "SWIFT FEET",
            Boon::Twin => "TWIN DASH",
            Boon::Wake => "INK WAKE",
            Boon::Wave => "WAVE",
            Boon::Well => "DEEP WELL",
            Boon::Thirst => "BLOTTER",
        }
    }
    pub fn what(self) -> &'static str {
        match self {
            Boon::Mend => "HEALS TWO HEARTS",
            Boon::Heart => "ONE MORE HEART, FULL",
            Boon::Edge => "EVERY SLASH CUTS DEEPER",
            Boon::Reach => "THE BLADE GROWS",
            Boon::Swift => "WALK FASTER",
            Boon::Twin => "ONE MORE DASH IN A ROW",
            Boon::Wake => "A DASH CUTS WHAT IT PASSES",
            Boon::Wave => "THE THIRD SLASH FLIES ON",
            Boon::Well => "THE BURST FILLS FASTER",
            Boon::Thirst => "EVERY TENTH FOE HEALS",
        }
    }
    /// How many times it can be taken.
    fn most(self) -> u8 {
        match self {
            Boon::Mend => 255,
            Boon::Heart => 5,
            Boon::Edge => 4,
            Boon::Reach | Boon::Swift | Boon::Well => 3,
            Boon::Twin => 2,
            Boon::Wake | Boon::Wave => 2,
            Boon::Thirst => 1,
        }
    }
    fn index(self) -> usize {
        self as usize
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
    pub ink: f32,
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
            ink: 0.0,
            boons: [0; BOONS.len()],
        }
    }
    pub fn has(&self, b: Boon) -> u8 {
        self.boons[b.index()]
    }
    fn take(&mut self, b: Boon) {
        self.boons[b.index()] = self.boons[b.index()].saturating_add(1);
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

/// What the player asks for.
#[derive(Clone, Copy, Debug, Default)]
pub struct Want {
    /// The stick, at most 1 long.
    pub go: V2,
    /// SLASH is down.
    pub slash: bool,
    /// Pressed since the last step.
    pub slashed: bool,
    pub dashed: bool,
    pub burst: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    Walk,
    /// The `n`th slash of three.
    Slash(u8),
    Dash,
    Fall,
    Dead,
}

#[derive(Clone, Debug)]
pub struct Hero {
    pub at: V2,
    pub face: f32,
    pub go: V2,
    pub doing: Doing,
    /// Time in it (s).
    pub t: f32,
    /// Way gone, for the legs.
    pub walked: f32,
    /// Cannot be hurt for this long.
    pub safe: f32,
    pub hurt: f32,
    pub burst: f32,
    dash_wait: f32,
    dashes: u8,
    dir: V2,
    lunge: V2,
    struck: bool,
    chain: u8,
    chain_t: f32,
    early_slash: f32,
    early_dash: f32,
    solid: V2,
    cut: Vec<u32>,
    dodged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Hops, then leaps on the knight.
    Blot,
    /// Runs its lance along a line. Runs off the edge if there is one.
    Lancer,
    /// A walking ink bottle: throws drops from afar.
    Bottle,
    /// Slow, much paper: slams the floor.
    Block,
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
    /// Thrown back by a hit.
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
    from: V2,
    push: V2,
    wait: f32,
    side: f32,
    hit: bool,
    turn: u32,
}

impl Foe {
    pub fn r(&self) -> f32 {
        match self.kind {
            Kind::Blot => 0.4,
            Kind::Lancer | Kind::Bottle => 0.38,
            Kind::Block => 0.65,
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
            Kind::Lancer => 20,
            Kind::Bottle => 25,
            Kind::Block => 40,
            Kind::Great => 300,
        }
    }
}

/// A blow's reach on the floor.
pub const LEAP_R: f32 = 0.95;
pub const GREAT_R: f32 = 2.1;
pub const SLAM_R: f32 = 1.9;
pub const DROP_R: f32 = 1.05;
pub const CHARGE: f32 = 7.5;
pub const LANE: f32 = 0.55;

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
    /// The knight's own slash, flying.
    Wave {
        at: V2,
        dir: V2,
        t: f32,
        cut: Vec<u32>,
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
    pub isle: &'static Isle,
    pub hero: Hero,
    pub foes: Vec<Foe>,
    pub shots: Vec<Shot>,
    pub bits: Vec<Bit>,
    pub gifts: Vec<Gift>,
    pub phase: Phase,
    pub phase_t: f32,
    pub time: f32,
    /// Hits in a row and the time left to go on.
    pub combo: u32,
    pub combo_t: f32,
    pub best_combo: u32,
    /// The foes are slow for this long.
    pub slow: f32,
    /// The game stands still for this long.
    pub stop: f32,
    /// Ink spilt since the last picture: where and how wide.
    pub spills: Vec<(V2, f32)>,
    /// The last thing worth telling, and since when.
    pub word: (&'static str, f32),
    /// How fast the foes are (the player's setting).
    pub pace: f32,
    pub dodges: u32,
    pub over_edge: u32,
    waves: Vec<Vec<Kind>>,
    rng: Rng,
    ids: u32,
    hurt_here: bool,
}

fn waves(floor: u32, rng: &mut Rng) -> Vec<Vec<Kind>> {
    if floor.is_multiple_of(GREAT) {
        let mut w = vec![vec![Kind::Great]];
        for _ in 1..floor / GREAT {
            w[0].push(if rng.below(2) == 0 {
                Kind::Lancer
            } else {
                Kind::Bottle
            });
        }
        if floor >= 3 * GREAT {
            // And another one after it.
            w.push(vec![Kind::Great, Kind::Blot, Kind::Blot]);
        }
        return w;
    }
    let mut left = 3 + floor as i32 * 2;
    let n = if floor < 3 { 2 } else { 3 };
    let each = (left + n - 1) / n;
    let mut out = Vec::new();
    while left > 0 && out.len() < 4 {
        let mut wave = Vec::new();
        let mut room = each.min(left);
        left -= room;
        while room > 0 && wave.len() < 7 {
            // One new kind of foe at a time, floor by floor.
            let known = match floor {
                1 => 1,
                2 => 2,
                3 => 3,
                _ => 4,
            };
            let (k, cost) = [
                (Kind::Blot, 1),
                (Kind::Lancer, 2),
                (Kind::Bottle, 2),
                (Kind::Block, 4),
            ][rng.below(known)];
            if cost <= room {
                room -= cost;
                wave.push(k);
            } else if room == 1 {
                room = 0;
                wave.push(Kind::Blot);
            }
        }
        out.push(wave);
    }
    // The new kind is met for certain.
    match floor {
        2 => out[0][0] = Kind::Lancer,
        3 => out[0][0] = Kind::Bottle,
        4 => out[0] = vec![Kind::Block],
        _ => {}
    }
    out.reverse();
    out
}

impl World {
    pub fn new(run: Run, pace: f32) -> World {
        let mut rng = Rng::new(run.seed ^ run.floor.wrapping_mul(7919));
        let isle = if run.floor.is_multiple_of(GREAT) {
            &ISLES[ARENA]
        } else if run.floor <= 4 {
            &ISLES[[0, 0, 2, 1, 4][run.floor as usize]]
        } else {
            &ISLES[1 + rng.below(ISLES.len() - 1)]
        };
        let at = isle.nearest(v2(0.0, -3.0));
        let waves = waves(run.floor, &mut rng);
        let hint = match run.floor {
            1 => "HOLD SLASH TO FIGHT",
            2 => "DASH OUT OF THE LANE",
            3 => "SLASH DROPS AS THEY FALL",
            4 => "DASH THROUGH A BLOW!",
            f if f % GREAT == 0 => "SOMETHING GREAT STIRS",
            _ => "",
        };
        World {
            hero: Hero {
                at,
                face: 0.0,
                go: V2::default(),
                doing: Doing::Walk,
                t: 0.0,
                walked: 0.0,
                safe: 0.6,
                hurt: 0.0,
                burst: 0.0,
                dash_wait: 0.0,
                dashes: 0,
                dir: v2(0.0, 1.0),
                lunge: V2::default(),
                struck: false,
                chain: 0,
                chain_t: 0.0,
                early_slash: 0.0,
                early_dash: 0.0,
                solid: at,
                cut: Vec::new(),
                dodged: false,
            },
            run,
            isle,
            foes: Vec::new(),
            shots: Vec::new(),
            bits: Vec::new(),
            gifts: Vec::new(),
            phase: Phase::Fight,
            phase_t: 0.0,
            time: 0.0,
            combo: 0,
            combo_t: 0.0,
            best_combo: 0,
            slow: 0.0,
            stop: 0.0,
            spills: Vec::new(),
            word: (hint, -2.0),
            pace,
            dodges: 0,
            over_edge: 0,
            waves,
            rng,
            ids: 0,
            hurt_here: false,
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

    /// How much more the hits in a row are worth.
    pub fn times(&self) -> u32 {
        1 + (self.combo / 5).min(4)
    }

    fn say(&mut self, s: &'static str) {
        self.word = (s, 0.0);
    }

    fn dashes(&self) -> u8 {
        1 + self.run.has(Boon::Twin)
    }

    pub fn reach(&self) -> f32 {
        REACH * (1.0 + 0.18 * self.run.has(Boon::Reach) as f32)
    }

    fn spawn(&mut self, kind: Kind, at: V2) {
        // Past the tenth floor they grow faster than any blade.
        let f = self.run.floor as i32;
        let f = f + (f - 10).max(0);
        let hp = match kind {
            Kind::Blot => 2 + f / 4,
            Kind::Lancer => 3 + f / 3,
            Kind::Bottle => 3 + f / 4,
            Kind::Block => 8 + f * 2 / 3,
            Kind::Great => 40 + 7 * (f - 5).max(0),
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
            from: at,
            push: V2::default(),
            wait: self.rng.range(0.3, 1.2),
            side,
            hit: false,
            turn: 0,
        };
        foe.set(Mood::Rise, 0.8);
        self.foes.push(foe);
    }

    /// A foe that stands there, for a picture.
    pub fn pose(&mut self, kind: Kind, at: V2, face: f32) {
        self.spawn(kind, at);
        if let Some(f) = self.foes.last_mut() {
            f.set(Mood::Roam, 0.0);
            f.face = face;
        }
    }

    fn send_wave(&mut self) {
        let Some(wave) = self.waves.pop() else {
            return;
        };
        for kind in wave {
            if kind == Kind::Great {
                let at = self.isle.nearest(v2(0.0, 2.0));
                self.spawn(kind, at);
                self.say("THE GREAT BLOT");
                continue;
            }
            // Somewhere free, not on top of the knight or of another.
            let mut best = (f32::MIN, V2::default());
            for _ in 0..12 {
                let p = v2(self.rng.range(-7.0, 7.0), self.rng.range(-4.5, 4.5));
                let p = self.isle.nearest(p);
                let near = self
                    .foes
                    .iter()
                    .map(|f| (f.at - p).len())
                    .fold(9.0, f32::min);
                let far = (p - self.hero.at).len();
                let score = near.min(2.5) + far.min(4.5);
                if score > best.0 {
                    best = (score, p);
                }
            }
            self.spawn(kind, best.1);
        }
    }

    /// One step of [`DT`].
    pub fn step(&mut self, w: &Want) {
        // Buttons are never lost, also while the game stands still.
        if w.slashed {
            self.hero.early_slash = EARLY;
        }
        if w.dashed {
            self.hero.early_dash = EARLY;
        }
        if self.stop > 0.0 {
            self.stop -= DT;
            return;
        }
        self.time += DT;
        self.phase_t += DT;
        self.word.1 += DT;
        self.slow = (self.slow - DT).max(0.0);
        if self.combo_t > 0.0 {
            self.combo_t -= DT;
            if self.combo_t <= 0.0 {
                self.combo = 0;
            }
        }
        let foe_dt = DT * self.pace * if self.slow > 0.0 { 0.3 } else { 1.0 };
        self.step_hero(w);
        self.step_foes(foe_dt);
        self.step_shots(foe_dt);
        self.step_bits();
        match self.phase {
            Phase::Fight => {
                if self.phase_t > 0.5 && !self.foes.iter().any(|f| f.alive()) {
                    if self.waves.is_empty() {
                        self.clear();
                    } else {
                        self.send_wave();
                    }
                }
            }
            Phase::Choose => self.choose(),
            _ => {}
        }
    }

    fn clear(&mut self) {
        self.phase = Phase::Choose;
        self.phase_t = 0.0;
        self.shots.retain(|s| matches!(s, Shot::Wave { .. }));
        self.run.score += 50 * self.run.floor;
        if self.hurt_here {
            self.say("CLEARED");
        } else {
            self.run.score += 100;
            self.say("UNTOUCHED! +100");
        }
        let mut free: Vec<Boon> = BOONS
            .into_iter()
            .filter(|b| *b != Boon::Mend && self.run.has(*b) < b.most())
            .collect();
        let mut three = Vec::new();
        if self.run.hp < self.run.most_hp {
            three.push(Boon::Mend);
        }
        while three.len() < 3 && !free.is_empty() {
            three.push(free.swap_remove(self.rng.below(free.len())));
        }
        // In a row, each on a square of its own, and none where the knight stands: one is
        // taken by walking to it.
        let n = three.len() as i32;
        let row = |z: f32| -> Vec<V2> {
            (0..n)
                .map(|i| {
                    let x = (i * 2 - (n - 1)) as f32 * 1.75;
                    self.isle.nearest(v2(x, z))
                })
                .collect()
        };
        let gap = |r: &Vec<V2>| {
            let near = r.iter().map(|p| (*p - self.hero.at).len());
            let apart = (1..r.len()).map(|i| (r[i] - r[i - 1]).len());
            near.chain(apart).fold(1.8, f32::min)
        };
        let rows: Vec<Vec<V2>> = [1.6, -1.4, 3.4, -3.4].map(row).into();
        let mut best = 0;
        for i in 1..rows.len() {
            if gap(&rows[i]) > gap(&rows[best]) + 0.01 {
                best = i;
            }
        }
        for (at, boon) in rows[best].iter().zip(three) {
            self.gifts.push(Gift { at: *at, boon });
        }
    }

    /// The gift the knight stands at.
    pub fn near_gift(&self) -> Option<&Gift> {
        self.gifts
            .iter()
            .find(|g| (g.at - self.hero.at).len() < 0.85)
    }

    fn choose(&mut self) {
        let near = self.near_gift().map(|g| g.boon);
        if let (Some(b), true) = (near, self.phase_t > 0.6) {
            self.run.take(b);
            self.say(b.name());
            self.phase = Phase::Leave;
            self.phase_t = 0.0;
        }
        if self.gifts.is_empty() && self.phase_t > 1.0 {
            self.phase = Phase::Leave;
            self.phase_t = 0.0;
        }
    }

    // The knight.

    /// The foe a slash turns to.
    fn target(&self, reach: f32) -> Option<usize> {
        let h = &self.hero;
        let look = if h.go.len() > 0.3 {
            h.go.unit()
        } else {
            V2::at_angle(h.face)
        };
        let mut best = (f32::MAX, None);
        for (i, f) in self.foes.iter().enumerate() {
            if !f.alive() || f.mood == Mood::Rise && f.t < 0.3 {
                continue;
            }
            let d = f.at - h.at;
            let gap = d.len() - f.r();
            if gap > reach {
                continue;
            }
            // Near ones first, those ahead before those behind.
            let score = gap + 1.1 * (1.0 - d.unit().dot(look));
            if score < best.0 {
                best = (score, Some(i));
            }
        }
        best.1
    }

    fn step_hero(&mut self, w: &Want) {
        let reach = self.reach();
        let speed = SPEED * (1.0 + 0.12 * self.run.has(Boon::Swift) as f32);
        let wake = self.run.has(Boon::Wake);
        {
            let h = &mut self.hero;
            h.t += DT;
            h.early_slash = (h.early_slash - DT).max(0.0);
            h.early_dash = (h.early_dash - DT).max(0.0);
            h.safe = (h.safe - DT).max(0.0);
            h.hurt = (h.hurt - DT).max(0.0);
            h.burst = (h.burst - DT).max(0.0);
            h.chain_t = (h.chain_t - DT).max(0.0);
            if h.dash_wait > 0.0 {
                h.dash_wait -= DT;
                if h.dash_wait <= 0.0 {
                    h.dashes = 0;
                }
            }
            h.go = if w.go.len() > 1.0 { w.go.unit() } else { w.go };
        }
        match self.hero.doing {
            Doing::Dead => return,
            Doing::Fall => {
                if self.hero.t > FALL_S {
                    self.hero.at = self.hero.solid;
                    self.hero.doing = Doing::Walk;
                    self.hero.safe = 1.0;
                    self.wound(true);
                }
                return;
            }
            _ => {}
        }
        if w.burst && self.run.ink >= 100.0 && self.phase == Phase::Fight {
            self.do_burst();
        }
        let ready = match self.hero.doing {
            Doing::Walk => true,
            Doing::Slash(_) => self.hero.t > SLASH_S,
            Doing::Dash => self.hero.t > DASH_S,
            _ => false,
        };
        if ready && self.hero.doing == Doing::Dash {
            self.land();
            if self.hero.doing == Doing::Fall {
                return;
            }
        }
        // A dash breaks off a slash once it has struck.
        let may_dash = ready || matches!(self.hero.doing, Doing::Slash(_)) && self.hero.struck;
        if self.hero.early_dash > 0.0 && may_dash && self.hero.dashes < self.dashes() {
            let most = self.dashes();
            let h = &mut self.hero;
            h.early_dash = 0.0;
            h.dir = if h.go.len() > 0.2 {
                h.go.unit()
            } else {
                V2::at_angle(h.face)
            };
            h.face = h.dir.angle();
            h.doing = Doing::Dash;
            h.t = 0.0;
            h.dashes += 1;
            h.dash_wait = if h.dashes >= most { DASH_WAIT } else { 0.4 };
            h.safe = h.safe.max(DASH_S + 0.08);
            h.cut.clear();
            h.dodged = false;
        } else if ready && (self.hero.early_slash > 0.0 || w.slash) && self.phase != Phase::Leave {
            let n = if self.hero.chain_t > 0.0 {
                self.hero.chain % 3 + 1
            } else {
                1
            };
            let at = self.target(reach + 1.3).map(|i| {
                let f = &self.foes[i];
                (f.at - self.hero.at, f.r())
            });
            let h = &mut self.hero;
            h.early_slash = 0.0;
            h.lunge = V2::default();
            if let Some((d, r)) = at {
                h.face = d.angle();
                // Up to the foe, not into it.
                let step = (d.len() - r - 0.75).clamp(0.0, 1.5);
                h.lunge = d.unit() * (step / 0.1);
            } else if h.go.len() > 0.2 {
                h.face = h.go.angle();
                h.lunge = h.go.unit() * 3.0;
            }
            h.doing = Doing::Slash(n);
            h.t = 0.0;
            h.struck = false;
            h.chain = n;
        } else if ready && self.hero.doing != Doing::Walk {
            self.hero.doing = Doing::Walk;
            self.hero.t = 0.0;
        }
        match self.hero.doing {
            Doing::Walk => {
                let h = &mut self.hero;
                let l = h.go.len();
                if l > 0.05 {
                    h.face += turn(h.face, h.go.angle()) * 0.45;
                    let by = h.go * (speed * DT);
                    h.at = self.isle.slide(h.at, by, HERO_R, true);
                    h.walked += by.len();
                    h.solid = h.at;
                }
            }
            Doing::Slash(n) => {
                let h = &mut self.hero;
                let by = if h.t < 0.1 {
                    h.lunge * DT
                } else {
                    h.go * (speed * 0.35 * DT)
                };
                h.at = self.isle.slide(h.at, by, HERO_R, true);
                h.solid = h.at;
                if h.t >= SLASH_HIT && !h.struck {
                    h.struck = true;
                    h.chain_t = 0.6;
                    self.strike(n);
                }
            }
            Doing::Dash => {
                let from = self.hero.at;
                let by = self.hero.dir * (DASH_SPEED * DT);
                self.hero.at = self.isle.slide(from, by, HERO_R, false);
                if wake > 0 {
                    self.cut_passed(wake as i32 * 2);
                }
            }
            _ => {}
        }
    }

    /// The dash is over: on the floor, or not.
    fn land(&mut self) {
        let isle = self.isle;
        if isle.at(self.hero.at) == Square::Void {
            // A foot on the edge is enough.
            let near = isle.nearest(self.hero.at);
            let d = near - self.hero.at;
            if d.len() < 0.95 {
                self.hero.at = self.hero.at + d * 0.6;
            }
        }
        if isle.at(self.hero.at) == Square::Void {
            self.hero.doing = Doing::Fall;
            self.hero.t = 0.0;
            self.hero.safe = FALL_S + 1.0;
        } else {
            self.hero.solid = self.hero.at;
        }
    }

    fn cut_passed(&mut self, harm: i32) {
        let at = self.hero.at;
        let dir = self.hero.dir;
        let hits: Vec<u32> = self
            .foes
            .iter()
            .filter(|f| f.alive() && (f.at - at).len() < f.r() + 0.7)
            .map(|f| f.id)
            .filter(|id| !self.hero.cut.contains(id))
            .collect();
        for id in hits {
            self.hero.cut.push(id);
            self.hit(id, harm, dir * 3.0, false);
        }
    }

    fn strike(&mut self, n: u8) {
        let harm = 1 + self.run.has(Boon::Edge) as i32 + (n == 3) as i32;
        let reach = self.reach() * if n == 3 { 1.2 } else { 1.0 };
        let (at, face) = (self.hero.at, self.hero.face);
        let look = V2::at_angle(face);
        let hits: Vec<(u32, V2)> = self
            .foes
            .iter()
            .filter(|f| {
                let d = f.at - at;
                // The third goes all the way round.
                f.alive()
                    && f.y < 1.2
                    && d.len() < reach + f.r()
                    && (n == 3 || d.len() < f.r() + 0.3 || d.unit().dot(look) > 0.1)
            })
            .map(|f| (f.id, (f.at - at).unit()))
            .collect();
        let any = !hits.is_empty();
        for (id, d) in hits {
            let push = d * if n == 3 { 11.0 } else { 4.0 };
            self.hit(id, harm, push, n == 3);
        }
        if any {
            self.stop = if n == 3 { 0.1 } else { 0.05 };
        }
        // Drops in the air are cut too, when they come low.
        let mut cut = 0;
        self.shots.retain(|s| match s {
            Shot::Drop { from, to, t, lasts } => {
                let k = t / lasts;
                let p = *from + (*to - *from) * k;
                let gone = k > 0.55 && (p - at).len() < reach + 0.3;
                cut += gone as u32;
                !gone
            }
            _ => true,
        });
        if cut > 0 {
            self.run.score += 5 * cut;
            self.fill(6.0);
        }
        if n == 3 && self.run.has(Boon::Wave) > 0 {
            self.shots.push(Shot::Wave {
                at: at + look * 0.8,
                dir: look,
                t: 0.0,
                cut: Vec::new(),
            });
        }
    }

    fn fill(&mut self, by: f32) {
        let k = 1.0 + 0.35 * self.run.has(Boon::Well) as f32;
        let was = self.run.ink;
        self.run.ink = (was + by * k).min(100.0);
        if was < 100.0 && self.run.ink >= 100.0 {
            self.say("BURST IS READY");
        }
    }

    fn do_burst(&mut self) {
        self.run.ink = 0.0;
        self.hero.burst = 0.45;
        self.hero.safe = self.hero.safe.max(0.6);
        self.stop = 0.14;
        let at = self.hero.at;
        self.shots.retain(|s| matches!(s, Shot::Wave { .. }));
        let harm = 4 + 2 * self.run.has(Boon::Edge) as i32;
        let hits: Vec<(u32, V2)> = self
            .foes
            .iter()
            .filter(|f| f.alive() && (f.at - at).len() < BURST_R + f.r())
            .map(|f| (f.id, (f.at - at).unit()))
            .collect();
        for (id, d) in hits {
            self.hit(id, harm, d * 13.0, true);
        }
        self.spills.push((at, 1.1));
    }

    /// Foe `id` is hit. `heavy`: it is thrown off its feet.
    fn hit(&mut self, id: u32, harm: i32, push: V2, heavy: bool) {
        let Some(i) = self.foes.iter().position(|f| f.id == id) else {
            return;
        };
        self.combo += 1;
        self.combo_t = COMBO_S;
        self.best_combo = self.best_combo.max(self.combo);
        self.fill(4.0);
        let f = &mut self.foes[i];
        f.hp -= harm;
        f.flash = 0.13;
        if f.hp <= 0 {
            let f = self.foes.remove(i);
            self.dies(&f, push);
            return;
        }
        let f = &mut self.foes[i];
        match f.kind {
            Kind::Great => {}
            Kind::Block => {
                if heavy && f.mood != Mood::Strike {
                    f.push = push * 0.45;
                }
            }
            // A blow on its way is not stopped by a light slash: step out of it, or
            // land the third.
            _ if !heavy && (f.mood == Mood::Strike || f.mood == Mood::Warn && f.part() > 0.5) => {}
            _ => {
                f.push = push;
                f.y = 0.0;
                f.set(Mood::Reel, if heavy { 0.6 } else { 0.34 });
            }
        }
    }

    fn dies(&mut self, f: &Foe, push: V2) {
        self.run.score += f.worth() * self.times();
        self.run.kills += 1;
        if self.run.has(Boon::Thirst) > 0 && self.run.kills.is_multiple_of(10) {
            self.run.hp = (self.run.hp + 1).min(self.run.most_hp);
        }
        self.fill(5.0);
        if f.mood == Mood::Fall {
            return;
        }
        let n = if f.kind == Kind::Great { 18 } else { 6 };
        let r = f.r();
        self.spills.push((f.at, r * 1.5));
        for _ in 0..n {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            let go = V2::at_angle(a) * self.rng.range(1.0, 3.5) + push * 0.25;
            self.bits.push(Bit {
                at: f.at,
                y: f.y + r,
                size: self.rng.range(0.1, 0.2) * (0.7 + r * 0.6),
                go,
                vy: self.rng.range(2.5, 6.0),
            });
        }
        if f.kind == Kind::Great {
            self.stop = 0.3;
            self.slow = 1.0;
            // What it called goes with it.
            let rest: Vec<u32> = self
                .foes
                .iter()
                .filter(|f| f.alive())
                .map(|f| f.id)
                .collect();
            for id in rest {
                if let Some(i) = self.foes.iter().position(|f| f.id == id) {
                    let f = self.foes.remove(i);
                    self.dies(&f, V2::default());
                }
            }
        }
    }

    /// A blow lands on the knight, if it can.
    fn blow(&mut self) {
        if self.phase != Phase::Fight || matches!(self.hero.doing, Doing::Dead | Doing::Fall) {
            return;
        }
        if self.hero.doing == Doing::Dash {
            if !self.hero.dodged {
                self.hero.dodged = true;
                self.dodges += 1;
                self.slow = 1.1;
                self.fill(18.0);
                self.run.score += 15;
                self.say("CLOSE!");
            }
            return;
        }
        if self.hero.safe > 0.0 {
            return;
        }
        self.wound(false);
    }

    fn wound(&mut self, fell: bool) {
        if self.phase != Phase::Fight {
            return;
        }
        self.run.hp -= 1;
        self.hurt_here = true;
        self.combo = 0;
        self.combo_t = 0.0;
        let h = &mut self.hero;
        h.hurt = 0.4;
        h.safe = 1.3;
        if !fell {
            self.stop = 0.12;
        }
        if self.run.hp <= 0 {
            self.run.hp = 0;
            h.doing = Doing::Dead;
            h.t = 0.0;
            self.phase = Phase::Over;
            self.phase_t = 0.0;
            self.spills.push((self.hero.at, 0.9));
        }
    }

    // The others.

    fn step_foes(&mut self, dt: f32) {
        let isle = self.isle;
        let hero = self.hero.at;
        // Only so many strike at once.
        let most = 2 + (self.run.floor as usize) / 4;
        let eager = (1.0 - 0.04 * self.run.floor as f32).max(0.4);
        let quick = (1.0 + 0.02 * self.run.floor as f32).min(1.4);
        let mut busy = self
            .foes
            .iter()
            .filter(|f| matches!(f.mood, Mood::Warn | Mood::Strike))
            .count();
        let fighting = self.phase == Phase::Fight;
        let mut blows = 0;
        let mut calls = Vec::new();
        let mut fallen = Vec::new();
        for i in 0..self.foes.len() {
            let mut f = self.foes[i].clone();
            f.t += dt;
            f.flash = (f.flash - DT).max(0.0);
            f.wait -= dt;
            let to = hero - f.at;
            let d = to.len();
            let great = f.kind == Kind::Great;
            let angry = great && f.hp * 2 < f.full;
            match f.mood {
                Mood::Rise => {
                    if f.t >= f.lasts {
                        f.set(Mood::Roam, 0.0);
                    }
                }
                Mood::Roam => {
                    f.face += turn(f.face, to.angle()) * (6.0 * dt).min(1.0);
                    let (speed, near, far) = match f.kind {
                        Kind::Blot => (2.3, 1.8, 2.8),
                        Kind::Lancer => (2.2, 3.6, 5.6),
                        Kind::Bottle => (1.6, 4.2, 7.0),
                        Kind::Block => (1.3, 0.0, 1.5),
                        Kind::Great => (1.5, 1.5, 3.0),
                    };
                    let mut go = if d > far || !isle.clear(f.at, hero) {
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
                        if j != i && gap < 0.4 {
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
                            (k < 0.66) as u8 as f32 * 1.5,
                            high * 4.0 * air * (1.0 - air),
                        )
                    } else {
                        (1.0, 0.0)
                    };
                    f.y = y.max(0.0);
                    let r = f.r().min(0.45);
                    let run = run * quick;
                    let next = isle.slide(f.at, go * (speed * run * dt), r, true);
                    if (next - f.at).len() < go.len() * speed * run * dt * 0.2 && run > 0.0 {
                        f.side = -f.side;
                    }
                    f.at = next;
                    let in_reach = match f.kind {
                        Kind::Blot => d < 4.0,
                        Kind::Lancer => d < 6.5,
                        Kind::Bottle => d < 9.0,
                        Kind::Block => d < 1.9,
                        Kind::Great => true,
                    };
                    if fighting && in_reach && f.wait <= 0.0 && f.y < 0.06 && (busy < most || great)
                    {
                        busy += 1;
                        f.y = 0.0;
                        f.from = f.at;
                        f.turn += 1;
                        let warn = match f.kind {
                            Kind::Blot => WARN,
                            Kind::Lancer => 0.85,
                            Kind::Bottle => WARN,
                            Kind::Block => 0.85,
                            Kind::Great if angry => 0.75,
                            Kind::Great => 0.95,
                        };
                        f.set(Mood::Warn, warn);
                        f.aim = match f.kind {
                            Kind::Lancer => to.unit(),
                            Kind::Block => f.at + to.unit() * 0.9,
                            _ => {
                                let lead = if great { 0.0 } else { 0.35 };
                                let p = hero + self.hero.go * (lead * SPEED);
                                let way = p - f.at;
                                f.at + way.unit() * way.len().min(if great { 7.0 } else { 4.2 })
                            }
                        };
                        if matches!(f.kind, Kind::Blot | Kind::Great) {
                            f.aim = isle.nearest(f.aim) * 0.5 + f.aim * 0.5;
                            if isle.touches(f.aim, 0.3, Square::Block)
                                || isle.at(f.aim) != Square::Floor
                            {
                                f.aim = isle.nearest(f.aim);
                            }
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
                            Kind::Lancer => CHARGE / 13.0,
                            Kind::Bottle => 0.25,
                            Kind::Block => 0.16,
                            Kind::Great => 0.55,
                        };
                        f.set(Mood::Strike, lasts);
                    }
                }
                Mood::Strike => match f.kind {
                    Kind::Blot | Kind::Great => {
                        let k = f.part();
                        f.at = f.from + (f.aim - f.from) * k;
                        let high = if great { 3.0 } else { 1.7 };
                        f.y = high * 4.0 * k * (1.0 - k);
                        if f.t >= f.lasts {
                            f.at = f.aim;
                            f.y = 0.0;
                            let r = if great { GREAT_R } else { LEAP_R };
                            if (hero - f.at).len() < r + HERO_R * 0.5 {
                                blows += 1;
                            }
                            f.set(
                                Mood::Rest,
                                match (great, angry) {
                                    (true, true) => 0.9,
                                    (true, false) => 1.3,
                                    _ => 0.8,
                                },
                            );
                            if great {
                                calls.push((f.at, f.turn, angry));
                            }
                        }
                    }
                    Kind::Lancer => {
                        let by = f.aim * (13.0 * dt);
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
                            let lasts = 0.55 + (f.aim - f.at).len() * 0.07;
                            self.shots.push(Shot::Drop {
                                from: f.at,
                                to: f.aim,
                                t: 0.0,
                                lasts,
                            });
                            if self.run.floor > 6 {
                                let side = v2(to.z, -to.x).unit() * (1.9 * f.side);
                                self.shots.push(Shot::Drop {
                                    from: f.at,
                                    to: f.aim + side,
                                    t: 0.0,
                                    lasts: lasts + 0.2,
                                });
                            }
                        }
                        if f.t >= f.lasts {
                            f.set(Mood::Rest, 0.9);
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
                        f.wait = self.rng.range(0.4, 1.3) * eager * if angry { 0.4 } else { 1.0 };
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
            if f.push.len() > 0.05 && f.mood != Mood::Fall {
                f.at = isle.slide(f.at, f.push * dt, 0.3, false);
                f.push = f.push * (1.0 - 6.5 * dt).max(0.0);
                if f.push.len() < 1.2 {
                    f.push = V2::default();
                }
                if f.y < 0.1 && isle.at(f.at) == Square::Void {
                    f.set(Mood::Fall, 0.8);
                    fallen.push(f.clone());
                }
            }
            self.foes[i] = f;
        }
        for f in fallen {
            self.over_edge += 1;
            self.run.score += 10 * self.times();
            self.say("OVER THE EDGE!");
            self.dies(&f, V2::default());
        }
        self.foes.retain(|f| f.mood != Mood::Fall || f.t < f.lasts);
        if fighting {
            for _ in 0..blows {
                self.blow();
            }
        }
        for (at, n, angry) in calls {
            self.great_lands(at, n, angry);
        }
    }

    /// What the great blot does when it comes down: a ring, or a rain, or help.
    fn great_lands(&mut self, at: V2, n: u32, angry: bool) {
        self.spills.push((at, 1.6));
        let ring = |at| Shot::Ring {
            at,
            r: 1.4,
            most: 7.5,
            hit: false,
        };
        match n % 3 {
            1 => self.shots.push(ring(at)),
            2 => {
                let drops = if angry { 7 } else { 5 };
                let off = self.rng.range(0.0, 1.0);
                for k in 0..drops {
                    let a = (k as f32 + off) * std::f32::consts::TAU / drops as f32;
                    let to = at + V2::at_angle(a) * self.rng.range(2.6, 4.2);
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
                let helpers = self.foes.iter().filter(|f| f.alive()).count() - 1;
                for k in helpers..2 {
                    let p = at + v2(if k == 0 { 2.2 } else { -2.2 }, -0.6);
                    let p = self.isle.nearest(p);
                    self.spawn(Kind::Blot, p);
                }
            }
        }
    }

    fn step_shots(&mut self, dt: f32) {
        let hero = self.hero.at;
        let mut blows = 0;
        let mut cuts: Vec<(u32, V2)> = Vec::new();
        let mut spills = Vec::new();
        let isle = self.isle;
        let foes = &self.foes;
        self.shots.retain_mut(|s| match s {
            Shot::Drop { to, t, lasts, .. } => {
                *t += dt;
                if *t < *lasts {
                    return true;
                }
                if (hero - *to).len() < DROP_R + HERO_R * 0.5 {
                    blows += 1;
                }
                if isle.at(*to) == Square::Floor {
                    spills.push((*to, 0.6));
                }
                false
            }
            Shot::Ring { at, r, most, hit } => {
                *r += 5.2 * dt;
                if !*hit && ((hero - *at).len() - *r).abs() < 0.28 {
                    *hit = true;
                    blows += 1;
                }
                *r < *most
            }
            Shot::Wave { at, dir, t, cut } => {
                *t += DT;
                *at = *at + *dir * (11.0 * DT);
                for f in foes {
                    if f.alive() && !cut.contains(&f.id) && (f.at - *at).len() < f.r() + 0.8 {
                        cut.push(f.id);
                        cuts.push((f.id, *dir * 5.0));
                    }
                }
                *t < 0.6 && isle.at(*at) != Square::Block
            }
        });
        self.spills.append(&mut spills);
        let harm = self.run.has(Boon::Wave) as i32 + self.run.has(Boon::Edge) as i32;
        for (id, push) in cuts {
            self.hit(id, harm, push, false);
        }
        for _ in 0..blows {
            self.blow();
        }
    }

    fn step_bits(&mut self) {
        let isle = self.isle;
        let spills = &mut self.spills;
        self.bits.retain_mut(|b| {
            b.vy -= 16.0 * DT;
            b.y += b.vy * DT;
            b.at = b.at + b.go * DT;
            if b.y > 0.0 {
                return true;
            }
            if isle.at(b.at) == Square::Floor {
                spills.push((b.at, b.size * 1.5));
                return false;
            }
            b.y > -4.0
        });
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

    fn go(w: &mut World, want: Want, steps: usize) {
        for _ in 0..steps {
            w.step(&want);
        }
    }

    fn press_slash() -> Want {
        Want {
            slashed: true,
            ..Want::default()
        }
    }

    #[test]
    fn a_slash_finds_a_foe_beside_the_knight() {
        let mut w = empty();
        w.spawn(Kind::Bottle, v2(2.2, 0.0));
        w.foes[0].set(Mood::Rest, 9.0);
        w.step(&press_slash());
        go(&mut w, Want::default(), 12);
        assert_eq!(w.foes[0].hp, w.foes[0].full - 1);
        assert!(w.hero.at.x > 0.5, "it stepped up to it");
    }

    #[test]
    fn a_button_pressed_early_is_not_lost() {
        let mut w = empty();
        w.step(&press_slash());
        go(&mut w, Want::default(), 5);
        w.step(&press_slash());
        go(&mut w, Want::default(), 9);
        assert_eq!(w.hero.doing, Doing::Slash(2));
    }

    #[test]
    fn a_dash_through_a_blow_slows_the_foes_and_does_not_hurt() {
        let mut w = empty();
        let hp = w.run.hp;
        w.step(&Want {
            dashed: true,
            go: v2(1.0, 0.0),
            ..Want::default()
        });
        assert_eq!(w.hero.doing, Doing::Dash);
        w.blow();
        assert_eq!((w.run.hp, w.dodges), (hp, 1));
        assert!(w.slow > 1.0);
        w.hero.doing = Doing::Walk;
        w.hero.safe = 0.0;
        w.blow();
        assert_eq!(w.run.hp, hp - 1);
    }

    #[test]
    fn a_dash_off_the_island_costs_a_heart_and_puts_the_knight_back() {
        let mut w = empty();
        let hp = w.run.hp;
        w.hero.at = v2(7.0, 0.0);
        w.hero.solid = w.hero.at;
        w.spawn(Kind::Bottle, v2(-6.0, 0.0));
        w.step(&Want {
            dashed: true,
            go: v2(1.0, 0.0),
            ..Want::default()
        });
        go(&mut w, Want::default(), 80);
        assert_eq!(w.run.hp, hp - 1);
        assert_eq!(w.isle.at(w.hero.at), Square::Floor);
    }

    #[test]
    fn the_third_slash_throws_a_foe_over_the_edge() {
        let mut w = empty();
        w.hero.at = v2(6.0, 0.0);
        w.spawn(Kind::Lancer, v2(7.1, 0.0));
        let id = w.foes[0].id;
        w.hit(id, 1, v2(11.0, 0.0), true);
        go(&mut w, Want::default(), 30);
        assert_eq!(w.over_edge, 1);
    }

    #[test]
    fn every_blow_is_announced() {
        // Whatever strikes was seen warning for long enough before.
        for seed in 0..6 {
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
            assert!(
                w.run.hp < 999,
                "standing still is not safe on {}",
                w.run.floor
            );
        }
    }

    #[test]
    fn gifts_never_rise_where_the_knight_stands_nor_on_one_another() {
        for isle in &crate::isle::ISLES {
            for col in 0..crate::isle::COLS {
                for row in 0..crate::isle::ROWS {
                    if isle.square(col, row) != Square::Floor {
                        continue;
                    }
                    let mut w = empty();
                    w.isle = isle;
                    w.hero.at = Isle::mid(col, row);
                    w.clear();
                    for (i, g) in w.gifts.iter().enumerate() {
                        assert!((g.at - w.hero.at).len() > 0.9);
                        assert!(w.gifts[..i].iter().all(|o| (o.at - g.at).len() > 1.5));
                    }
                }
            }
        }
    }

    #[test]
    fn a_blow_well_on_its_way_is_stopped_only_by_a_heavy_slash() {
        for (heavy, mood) in [(false, Mood::Warn), (true, Mood::Reel)] {
            let mut w = empty();
            w.spawn(Kind::Bottle, v2(1.5, 0.0));
            w.foes[0].set(Mood::Warn, 1.0);
            w.foes[0].t = 0.6;
            let id = w.foes[0].id;
            w.hit(id, 1, v2(1.0, 0.0), heavy);
            assert_eq!(w.foes[0].mood, mood);
        }
    }

    #[test]
    fn a_cleared_floor_gives_three_gifts_and_one_leads_on() {
        let mut w = empty();
        w.waves.clear();
        w.run.hp = 2;
        go(&mut w, Want::default(), 60);
        assert_eq!(w.phase, Phase::Choose);
        assert_eq!(w.gifts.len(), 3);
        assert_eq!(w.gifts[0].boon, Boon::Mend);
        for g in &w.gifts {
            assert!(
                (g.at - w.hero.at).len() > 1.0,
                "none rises under the knight"
            );
        }
        w.hero.at = w.gifts[0].at;
        go(&mut w, Want::default(), 40);
        assert!(w.left());
        let n = w.next();
        assert_eq!((n.run.floor, n.run.hp), (2, 4));
    }
}
