//! What the world looks like: the island, the figures and the marks on the floor.
//!
//! **Black is the knight, paper is everybody else**: a glance at a small moving thing on
//! a panel that is a moment behind must tell the two apart. A mark on the floor fills from
//! its middle as the blow comes nearer; only the edge of the filling turns dots.

use std::f32::consts::PI;

use crate::isle::{Isle, Square, COLS, ROWS};
use crate::math::{v2, v3, Place, Rng, V2, V3};
use crate::raster::{Camera, Paint, Raster, BLACK, GREY, H, INKY, PAPER, STONE, W, WHITE};
use crate::world::{
    Boon, Doing, Foe, Hero, Kind, Mood, Phase, Shot, World, BURST_R, CHARGE, DROP_R, GREAT_R, LANE,
    LEAP_R, SLAM_R,
};

/// The depth of an island.
const THICK: f32 = 1.5;

/// The figures are drawn this much bigger than the rules have them.
const BIG: f32 = 1.36;

/// Draw the island for good.
pub fn room(r: &mut Raster, isle: &Isle, seed: u32) {
    let mut rng = Rng::new(seed);
    r.bake();
    // Far squares first: the side of one is behind the top of the next.
    for row in 0..ROWS {
        for col in 0..COLS {
            let q = isle.square(col, row);
            if q == Square::Void {
                continue;
            }
            let m = Isle::mid(col, row);
            let (x0, x1, z0, z1) = (m.x - 0.5, m.x + 0.5, m.z - 0.5, m.z + 0.5);
            // White and nearly white squares.
            let grey = if (col + row) % 2 == 0 { 255 } else { 236 };
            r.floor(
                &[
                    v3(x0, 0.0, z0),
                    v3(x0, 0.0, z1),
                    v3(x1, 0.0, z1),
                    v3(x1, 0.0, z0),
                ],
                grey,
            );
            if isle.square(col, row + 1) == Square::Void {
                // The side that faces the player, in courses of stone.
                for k in 0..3 {
                    let (a, b) = (-THICK * k as f32 / 3.0, -THICK * (k + 1) as f32 / 3.0);
                    let g = [128u8, 88, 48][k] + (rng.below(2) * 12) as u8;
                    r.sheet(
                        &[v3(x0, a, z0), v3(x1, a, z0), v3(x1, b, z0), v3(x0, b, z0)],
                        Paint(g, g),
                        None,
                    );
                }
            }
            if q == Square::Block {
                let p = Place::at(m.up(0.0));
                r.cuboid(&p, v3(-0.5, 0.0, -0.5), v3(0.5, 0.95, 0.5), STONE, true);
                r.cuboid(&p, v3(-0.36, 0.95, -0.36), v3(0.36, 1.1, 0.36), WHITE, true);
            }
        }
    }
    r.baked();
}

/// Ink that was spilt stays on the floor.
pub fn spill(r: &mut Raster, at: V2, size: f32, rng: &mut Rng) {
    let n = 11;
    let pts: Vec<V3> = (0..n)
        .map(|k| {
            let a = k as f32 * 2.0 * PI / n as f32;
            (at + V2::at_angle(a) * (size * rng.range(0.55, 1.0))).up(0.0)
        })
        .collect();
    // The outline need not be convex; its triangles are.
    for k in 0..n {
        r.spill(&[at.up(0.0), pts[k], pts[(k + 1) % n]]);
    }
}

/// The picture of the world as it is now (between [`Raster::begin`] and `finish`).
pub fn draw(r: &mut Raster, w: &World) {
    // On the floor first: marks, then shadows.
    for f in &w.foes {
        warning(r, f);
    }
    for s in &w.shots {
        match s {
            Shot::Drop { to, t, lasts, .. } => target(r, *to, DROP_R, t / lasts),
            Shot::Ring { at, r: at_r, .. } => {
                r.ring(at.up(0.0), (at_r - 0.32).max(0.0), at_r + 0.12, 0)
            }
            Shot::Wave { .. } => {}
        }
    }
    if w.hero.burst > 0.0 {
        let k = 1.0 - w.hero.burst / 0.45;
        let r1 = BURST_R * (0.45 + 0.55 * k.min(0.6) / 0.6);
        r.ring(w.hero.at.up(0.0), r1 * 0.72, r1, 0);
    }
    for f in &w.foes {
        if f.mood != Mood::Fall {
            r.shadow(f.at.up(0.0), f.r() * (1.0 - 0.12 * f.y).max(0.5));
        }
    }
    if w.hero.doing != Doing::Fall {
        r.shadow(w.hero.at.up(0.0), 0.36);
    }
    for f in &w.foes {
        foe(r, f, w.time);
    }
    knight(r, &w.hero, w.reach());
    for s in &w.shots {
        match s {
            Shot::Drop { from, to, t, lasts } => {
                let k = t / lasts;
                let y = 0.7 * (1.0 - k) + (2.0 + (*to - *from).len() * 0.2) * 4.0 * k * (1.0 - k);
                let p = *from + (*to - *from) * k;
                r.shadow(p.up(0.0), 0.2);
                r.ball(&Place::at(p.up(y + 0.2)), 7, 0.27, BLACK);
            }
            Shot::Wave { at, dir, .. } => swoosh(r, *at - *dir * 0.8, dir.angle(), 0.9, 1.4, 0.75),
            Shot::Ring { .. } => {}
        }
    }
    for b in &w.bits {
        let s = b.size * 0.5;
        r.cuboid(
            &Place::at(b.at.up(b.y)),
            v3(-s, -s, -s),
            v3(s, s, s),
            INKY,
            false,
        );
    }
    words(r, w);
    let near = w.near_gift().map(|g| g.boon);
    if w.phase == Phase::Choose {
        // They rise out of the floor.
        let up = (w.phase_t * 2.0).min(1.0);
        for g in &w.gifts {
            gift(r, g.at, g.boon, up);
        }
        for g in &w.gifts {
            let s = r.cam.show(g.at.up(2.05));
            if up >= 1.0 {
                r.sign(
                    g.boon.name(),
                    s.x as i32,
                    s.y as i32,
                    2,
                    near == Some(g.boon),
                );
            }
        }
    }
}

/// Words, in the dark above the island, and the hits in a row below it.
fn words(r: &mut Raster, w: &World) {
    let gift = w.near_gift().filter(|_| w.phase == Phase::Choose);
    let word = match (w.phase, gift) {
        (Phase::Over, _) => "THE INK RUNS DRY",
        (_, Some(g)) => g.boon.what(),
        _ if w.word.1 < 1.5 => w.word.0,
        (Phase::Choose, _) => "CHOOSE A GIFT",
        _ => "",
    };
    if !word.is_empty() {
        r.sign(word, W as i32 / 2, 34, 4, true);
    }
    if w.combo >= 3 && w.phase == Phase::Fight {
        let s = match w.times() {
            1 => format!("{} HITS", w.combo),
            k => format!("{} HITS  SCORE \u{d7}{k}", w.combo),
        };
        r.sign(&s, W as i32 / 2, H as i32 - 20, 3, true);
    }
}

/// A round mark whose filling grows until the blow lands.
fn target(r: &mut Raster, at: V2, size: f32, part: f32) {
    let m = at.up(0.0);
    r.disc(m, size, 0);
    r.disc(m, size - 0.1, 214);
    // In steps, so that it is still for a moment between them.
    let k = (part * 8.0).floor() / 8.0;
    r.disc(m, (size - 0.1) * k.min(1.0), 40);
}

fn warning(r: &mut Raster, f: &Foe) {
    // The mark stays through the leap: it is where the foe comes down.
    let part = match f.mood {
        Mood::Warn => f.part() * 0.6,
        Mood::Strike => 0.6 + 0.4 * f.part(),
        _ => return,
    };
    match f.kind {
        Kind::Blot => target(r, f.aim, LEAP_R, part),
        Kind::Great => target(r, f.aim, GREAT_R, part),
        Kind::Block => target(
            r,
            f.aim,
            SLAM_R,
            f.part().max((f.mood == Mood::Strike) as u8 as f32),
        ),
        Kind::Lancer if f.mood == Mood::Warn => {
            let side = v2(f.aim.z, -f.aim.x) * (LANE * 0.5);
            let lane = |r: &mut Raster, a: f32, b: f32, k: f32, grey| {
                let (a, b) = (f.at + f.aim * a, f.at + f.aim * b);
                let s = side * k;
                r.mark(
                    &[
                        (a - s).up(0.0),
                        (b - s).up(0.0),
                        (b + s).up(0.0),
                        (a + s).up(0.0),
                    ],
                    grey,
                );
            };
            lane(r, 0.4, CHARGE, 1.0, 0);
            lane(r, 0.5, CHARGE - 0.1, 0.72, 214);
            let k = (f.part() * 8.0).floor() / 8.0;
            lane(r, 0.5, 0.5 + (CHARGE - 0.6) * k, 0.72, 40);
        }
        _ => {}
    }
}

/// The blade's way through the air: a crescent from behind to where the blade is.
fn swoosh(r: &mut Raster, at: V2, face: f32, from: f32, to: f32, y: f32) {
    crescent(r, at, face - from, face + from, 0.55, to, y);
}

fn crescent(r: &mut Raster, at: V2, a0: f32, a1: f32, inner: f32, outer: f32, y: f32) {
    let n = 9;
    let mut id = None;
    let p = |k: usize| {
        let u = k as f32 / n as f32;
        let d = V2::at_angle(a0 + (a1 - a0) * u);
        // Widest two thirds along.
        let fat = (u * 1.5).min(1.0) * ((1.0 - u) * 5.0).min(1.0);
        let r0 = outer - (outer - inner) * fat.max(0.03);
        ((at + d * r0).up(y), (at + d * outer).up(y))
    };
    for k in 0..n {
        let ((a, b), (c, d)) = (p(k), p(k + 1));
        id = Some(r.sheet(&[a, b, d, c], INKY, id));
    }
}

/// The knight: a black cloak, a pointed hood, a white face and a white blade.
fn knight(r: &mut Raster, h: &Hero, reach: f32) {
    // A hurt knight blinks, slowly enough for the panel.
    if h.hurt <= 0.0 && h.safe > 0.3 && h.doing == Doing::Walk && (h.safe / 0.16) as i32 % 2 == 1 {
        r.disc(h.at.up(0.0), 0.32, 0);
        return;
    }
    let mut y = 0.0;
    let mut lean = 0.0;
    let mut squat = 1.0;
    let running = h.doing == Doing::Walk && h.go.len() > 0.05;
    // The step in four poses: fewer dots turn than for a smooth one, and it reads better.
    let step = (h.walked * 2.2) as i32 % 4;
    if running {
        lean = 0.2;
        y = if step % 2 == 0 { 0.0 } else { 0.07 };
    }
    let mut blade = (0.65f32, 0.55f32, 0.15f32);
    match h.doing {
        Doing::Dash => {
            lean = 0.75;
            squat = 0.86;
        }
        Doing::Fall => y = -9.0 * h.t * h.t,
        Doing::Dead => {
            lean = -(h.t * 6.0).min(1.45);
            y = -lean * 0.36;
            squat = 0.9;
        }
        Doing::Slash(n) => {
            lean = 0.22;
            let k = (h.t / 0.13).min(1.0);
            let (a0, a1) = match n {
                1 => (1.7, -1.5),
                2 => (-1.7, 1.5),
                _ => (2.2, 2.2 - 2.0 * PI),
            };
            let a = a0 + (a1 - a0) * k;
            blade = (a, 0.0, 0.0);
            let out = reach * if n == 3 { 1.2 } else { 1.0 } + 0.25;
            if h.t < 0.23 {
                // The tail catches up with the blade.
                let tail = a0 + (a1 - a0) * ((h.t - 0.1) / 0.16).clamp(0.0, 0.8);
                crescent(r, h.at, h.face + tail, h.face + a, 0.7, out, 0.74);
            }
        }
        Doing::Walk => {}
    }
    let base = Place::at(h.at.up(y)).yaw(h.face).scale(BIG, BIG, BIG);
    if running || matches!(h.doing, Doing::Dash) {
        let s = [0.2, 0.0, -0.2, 0.0][step as usize];
        for (x, z) in [(-0.13, s), (0.13, -s)] {
            let p = base.shift(x, 0.0, z);
            r.cuboid(&p, v3(-0.09, 0.0, -0.12), v3(0.09, 0.2, 0.16), INKY, false);
        }
    }
    let body = base.pitch(lean).scale(1.0, squat, 1.0);
    if h.doing == Doing::Dash {
        // Ink left hanging behind.
        for k in 1..4 {
            let p = h.at - V2::at_angle(h.face) * (0.55 * k as f32);
            let s = 0.34 - 0.08 * k as f32;
            r.ball(&Place::at(p.up(0.55)), 6, s, INKY);
        }
    }
    let foot = if running || h.doing == Doing::Dash {
        0.14
    } else {
        0.0
    };
    r.lathe(
        &body,
        8,
        &[(0.40, foot), (0.36, 0.3), (0.2, 0.95), (0.15, 1.05)],
        BLACK,
    );
    // The scarf, white: which way the knight faces, seen from any side.
    r.lathe(&body, 8, &[(0.2, 0.92), (0.27, 0.97), (0.2, 1.06)], PAPER);
    let wag = if running && step >= 2 { 0.18 } else { -0.1 };
    let tail = body.shift(0.0, 0.98, -0.2).yaw(wag);
    r.cuboid(
        &tail,
        v3(-0.08, -0.05, -0.5 - lean * 0.4),
        v3(0.08, 0.05, 0.0),
        PAPER,
        false,
    );
    let head = body.shift(0.0, 1.27, 0.02);
    r.ball(&head, 8, 0.27, PAPER);
    for x in [-0.1, 0.1] {
        let p = head.shift(x, 0.02, 0.24);
        r.cuboid(
            &p,
            v3(-0.045, -0.08, -0.05),
            v3(0.045, 0.08, 0.04),
            INKY,
            false,
        );
    }
    r.lathe(
        &head.shift(0.0, 0.05, -0.05).pitch(-0.35),
        8,
        &[(0.33, 0.0), (0.28, 0.14), (0.0, 0.75)],
        BLACK,
    );
    if matches!(h.doing, Doing::Dead | Doing::Fall) {
        return;
    }
    // The blade: held low while walking, swung flat in a slash.
    let long = reach - 0.35;
    let hand = if matches!(h.doing, Doing::Slash(_)) {
        Place::at(h.at.up(0.8))
            .yaw(h.face + blade.0)
            .shift(0.0, 0.0, 0.4)
    } else {
        base.shift(0.36, 0.62, 0.12)
            .yaw(blade.0)
            .pitch(-blade.1 + 0.9)
            .roll(blade.2)
    };
    r.cuboid(
        &hand,
        v3(-0.045, -0.045, -0.2),
        v3(0.045, 0.045, 0.06),
        INKY,
        false,
    );
    r.cuboid(
        &hand,
        v3(-0.17, -0.05, 0.04),
        v3(0.17, 0.05, 0.11),
        INKY,
        false,
    );
    let (a, b) = (0.075, 0.03);
    r.cuboid(&hand, v3(-a, -b, 0.11), v3(a, b, long), PAPER, false);
}

fn eyes(r: &mut Raster, p: &Place, apart: f32, s: f32) {
    for x in [-apart, apart] {
        let p = p.shift(x, 0.0, 0.0);
        r.cuboid(&p, v3(-s, -s * 1.7, -s), v3(s, s * 1.7, s), INKY, false);
    }
}

fn foe(r: &mut Raster, f: &Foe, time: f32) {
    let flash = f.flash > 0.0;
    // Grey ones flash white, white ones black.
    let flashed = match f.kind {
        Kind::Lancer | Kind::Bottle => INKY,
        _ => PAPER,
    };
    let paint = |p: Paint| if flash { flashed } else { p };
    let mut y = f.y;
    let mut wide = 1.0;
    let mut tall = 1.0;
    let mut lean = 0.0;
    let mut roll = 0.0;
    match f.mood {
        Mood::Rise => {
            // Out of a puddle of ink.
            let k = f.part();
            r.disc(f.at.up(0.0), f.r() * 1.3 * (k * 4.0).min(1.0), 0);
            tall = ((k - 0.25) / 0.75).max(0.02);
            wide = 1.0 + 0.4 * (1.0 - k);
        }
        Mood::Warn => {
            // It crouches.
            let k = (f.part() * 3.0).min(1.0);
            (tall, wide) = (1.0 - 0.28 * k, 1.0 + 0.16 * k);
        }
        Mood::Strike if matches!(f.kind, Kind::Blot | Kind::Great) => (tall, wide) = (1.2, 0.9),
        Mood::Reel => {
            lean = -0.5 * (1.0 - f.part());
            roll = 0.25 * (1.0 - f.part());
        }
        Mood::Rest if f.kind == Kind::Blot || f.kind == Kind::Great => {
            let k = (f.t * 5.0).min(1.0);
            (tall, wide) = (0.6 + 0.4 * k, 1.3 - 0.3 * k);
        }
        Mood::Fall => {
            y -= 9.0 * f.t * f.t;
            roll = f.t * 3.0;
        }
        _ => {}
    }
    let warn = f.mood == Mood::Warn;
    let base = Place::at(f.at.up(y)).yaw(f.face).scale(BIG, BIG, BIG);
    match f.kind {
        Kind::Blot => {
            let p = base.pitch(lean).roll(roll).scale(wide, tall, wide);
            let shape = [
                (0.3, 0.0),
                (0.47, 0.16),
                (0.44, 0.44),
                (0.26, 0.68),
                (0.0, 0.8),
            ];
            r.lathe(&p, 9, &shape, paint(GREY));
            eyes(
                r,
                &p.shift(0.0, 0.44, 0.4),
                0.14,
                if warn { 0.075 } else { 0.055 },
            );
        }
        Kind::Great => {
            let p = base.scale(wide * 2.0, tall * 1.8, wide * 2.0);
            let shape = [
                (0.34, 0.0),
                (0.47, 0.14),
                (0.45, 0.42),
                (0.28, 0.68),
                (0.0, 0.78),
            ];
            r.lathe(&p, 12, &shape, paint(GREY));
            eyes(r, &p.shift(0.0, 0.42, 0.41), 0.13, 0.05);
            r.cuboid(
                &p.shift(0.0, 0.24, 0.42),
                v3(-0.16, -0.03, -0.05),
                v3(0.16, 0.03, 0.05),
                INKY,
                false,
            );
            // Its crown.
            let c = base.shift(0.0, 1.17 * tall, 0.0);
            r.lathe(&c, 8, &[(0.62, 0.0), (0.66, 0.26), (0.0, 0.27)], WHITE);
            for k in 0..5 {
                let a = V2::at_angle(k as f32 * 2.0 * PI / 5.0);
                let q = c.shift(a.x * 0.52, 0.2, a.z * 0.52);
                r.lathe(&q, 4, &[(0.17, 0.0), (0.0, 0.5)], WHITE);
            }
        }
        Kind::Lancer => {
            let p = base
                .pitch(lean + if f.mood == Mood::Strike { 0.35 } else { 0.0 })
                .roll(roll);
            let p = p.scale(wide, tall, wide);
            let shape = [(0.36, 0.0), (0.3, 0.35), (0.2, 0.9), (0.0, 0.95)];
            r.lathe(&p, 6, &shape, paint(WHITE));
            let head = p.shift(0.0, 1.05, 0.0);
            r.lathe(
                &head,
                6,
                &[(0.17, -0.2), (0.24, 0.0), (0.0, 0.42)],
                paint(GREY),
            );
            r.cuboid(
                &head,
                v3(-0.15, -0.04, 0.1),
                v3(0.15, 0.04, 0.25),
                INKY,
                false,
            );
            // The lance: drawn back in the warning.
            let back = if warn { -0.45 } else { 0.0 };
            let l = base.shift(0.3, 0.62 * tall, back).pitch(PI / 2.0);
            r.lathe(
                &l,
                5,
                &[(0.045, -0.5), (0.05, 0.6), (0.13, 0.62), (0.0, 1.75)],
                paint(PAPER),
            );
        }
        Kind::Bottle => {
            let hop = if f.mood == Mood::Roam {
                ((time * 4.0) as i32 % 2) as f32 * 0.06
            } else {
                0.0
            };
            let back = if warn { -0.35 * f.part() } else { lean };
            let p = base
                .shift(0.0, hop, 0.0)
                .pitch(back)
                .roll(roll)
                .scale(wide, tall, wide);
            // Half full: ink below, glass above.
            r.lathe(
                &p,
                6,
                &[(0.36, 0.0), (0.42, 0.08), (0.42, 0.36)],
                paint(BLACK),
            );
            r.lathe(
                &p,
                6,
                &[(0.42, 0.36), (0.42, 0.62), (0.2, 0.78)],
                paint(WHITE),
            );
            r.lathe(
                &p,
                6,
                &[(0.17, 0.76), (0.17, 0.95), (0.23, 0.96), (0.23, 1.06)],
                paint(WHITE),
            );
            eyes(r, &p.shift(0.0, 0.53, 0.39), 0.13, 0.045);
        }
        Kind::Block => {
            let p = base.pitch(lean * 0.3).scale(wide, tall, wide);
            r.cuboid(
                &p,
                v3(-0.5, 0.0, -0.36),
                v3(0.5, 0.42, 0.36),
                paint(STONE),
                true,
            );
            r.cuboid(
                &p,
                v3(-0.62, 0.42, -0.42),
                v3(0.62, 1.15, 0.42),
                paint(STONE),
                true,
            );
            r.cuboid(
                &p,
                v3(-0.26, 1.15, -0.24),
                v3(0.26, 1.55, 0.28),
                paint(WHITE),
                true,
            );
            eyes(r, &p.shift(0.0, 1.36, 0.28), 0.12, 0.05);
            // Its arms go up in the warning and down in the blow.
            let up = match f.mood {
                Mood::Warn => -2.6 * (f.part() * 2.5).min(1.0),
                Mood::Strike => -2.6 + 3.4 * f.part(),
                Mood::Rest if f.t < 0.5 => 0.8,
                _ => 0.0,
            };
            for x in [-0.8f32, 0.8] {
                let a = p.shift(x, 1.0, 0.0).pitch(up);
                r.cuboid(
                    &a,
                    v3(-0.17, -0.85, -0.2),
                    v3(0.17, 0.1, 0.2),
                    paint(STONE),
                    true,
                );
            }
        }
    }
    // How much is left of one that takes many hits, in its own ink on the floor.
    if f.full >= 8 && f.hp < f.full && f.alive() && f.kind != Kind::Great {
        let s = r.cam.show(f.at.up(y + 2.5));
        let pips = "\u{2665}".repeat(((f.hp * 4 + f.full - 1) / f.full).max(1) as usize);
        r.sign(&pips, s.x as i32, s.y as i32, 2, false);
    }
}

/// A gift on its stand: rising by `up`.
fn gift(r: &mut Raster, at: V2, boon: Boon, up: f32) {
    let y = (up - 1.0) * 0.8;
    let p = Place::at(at.up(y));
    r.shadow(at.up(0.0), 0.5);
    r.cuboid(&p, v3(-0.38, 0.0, -0.38), v3(0.38, 0.55, 0.38), STONE, true);
    r.cuboid(
        &p,
        v3(-0.46, 0.55, -0.46),
        v3(0.46, 0.68, 0.46),
        WHITE,
        true,
    );
    let t = p.shift(0.0, 1.12, 0.0);
    match boon {
        Boon::Mend | Boon::Heart | Boon::Thirst => {
            for s in [-1.0, 1.0] {
                r.ball(&t.shift(0.13 * s, 0.1, 0.0), 8, 0.18, BLACK);
            }
            let q = t.pitch(PI);
            r.lathe(&q, 4, &[(0.3, -0.06), (0.0, 0.36)], BLACK);
        }
        Boon::Edge | Boon::Reach | Boon::Wave => {
            let q = t.pitch(-PI / 2.0 + 0.2).roll(0.0);
            r.cuboid(
                &q,
                v3(-0.08, -0.04, -0.2),
                v3(0.08, 0.04, 0.62),
                PAPER,
                false,
            );
            r.cuboid(
                &q,
                v3(-0.24, -0.06, -0.28),
                v3(0.24, 0.06, -0.18),
                INKY,
                false,
            );
            r.cuboid(
                &q,
                v3(-0.05, -0.05, -0.46),
                v3(0.05, 0.05, -0.28),
                INKY,
                false,
            );
        }
        Boon::Swift | Boon::Twin | Boon::Wake => {
            for k in 0..2 {
                let q = t
                    .shift(-0.16 + 0.3 * k as f32, 0.0, 0.0)
                    .yaw(0.0)
                    .roll(-PI / 2.0);
                r.lathe(&q, 4, &[(0.28, -0.1), (0.0, 0.24)], BLACK);
            }
        }
        Boon::Well => {
            r.ball(&t, 8, 0.24, BLACK);
            r.lathe(&t, 8, &[(0.2, 0.12), (0.0, 0.5)], BLACK);
        }
    }
}

/// The picture on the title screen.
pub fn title(r: &mut Raster) {
    let isle = Isle {
        rows: [
            "               ",
            "               ",
            "               ",
            "    .......    ",
            "   .........   ",
            "   .........   ",
            "    .......    ",
            "     .....     ",
            "               ",
            "               ",
        ],
    };
    r.cam = Camera::close_up();
    room(r, &isle, 3);
    let mut rng = Rng::new(5);
    spill(r, v2(1.6, 0.3), 0.9, &mut rng);
    spill(r, v2(-1.7, -0.9), 0.6, &mut rng);
    r.begin();
    let mut w = World::new(crate::world::Run::new(1), 1.0);
    w.word = ("", 9.0);
    w.hero.at = v2(-0.55, -0.9);
    w.hero.face = 2.45;
    w.hero.safe = 0.0;
    let scene = [
        (Kind::Great, v2(1.5, 1.3), 3.7),
        (Kind::Blot, v2(-2.5, 0.2), 2.4),
        (Kind::Lancer, v2(-1.5, 1.5), 2.8),
        (Kind::Bottle, v2(3.1, -0.3), 3.9),
    ];
    for (kind, at, face) in scene {
        w.pose(kind, at, face);
    }
    draw(r, &w);
    r.sign("INKBLADE", W as i32 / 2, 58, 11, true);
    r.finish(&mut Vec::new());
    r.cam = Camera::default();
}
