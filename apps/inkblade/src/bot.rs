//! A plain player of the game, for tests and for filming it: it goes for the nearest foe
//! and dashes away from marks. `slip` in a thousand steps it does not notice a mark, as
//! people do not.

use crate::isle::Square;
use crate::math::{v2, Rng, V2};
use crate::world::{Doing, Kind, Mood, Phase, Shot, Want, World, DROP_R, GREAT_R, LEAP_R, SLAM_R};

pub struct Bot {
    rng: Rng,
    slip: usize,
    /// It thinks this many steps behind what happens.
    wait: u32,
}

impl Bot {
    pub fn new(seed: u32, slip: usize) -> Bot {
        Bot {
            rng: Rng::new(seed),
            slip,
            wait: 0,
        }
    }

    /// The way out of a blow that is about to land.
    fn danger(w: &World) -> Option<V2> {
        let h = w.hero.at;
        let round = |at: V2, r: f32| {
            let d = h - at;
            (d.len() < r + 0.3).then(|| {
                if d.len() < 0.1 {
                    v2(0.0, -1.0)
                } else {
                    d.unit()
                }
            })
        };
        for f in &w.foes {
            let soon = f.mood == Mood::Strike || f.mood == Mood::Warn && f.part() > 0.55;
            if !soon {
                continue;
            }
            let out = match f.kind {
                Kind::Blot => round(f.aim, LEAP_R),
                Kind::Great => round(f.aim, GREAT_R),
                Kind::Block => round(f.aim, SLAM_R),
                Kind::Lancer => {
                    let d = h - f.at;
                    let side = v2(f.aim.z, -f.aim.x);
                    let off = d.dot(side);
                    (d.dot(f.aim) > 0.0 && off.abs() < 0.8)
                        .then(|| side * if off < 0.0 { -1.0 } else { 1.0 })
                }
                Kind::Bottle => None,
            };
            if out.is_some() {
                return out;
            }
        }
        for s in &w.shots {
            let out = match s {
                Shot::Drop { to, t, lasts, .. } if t / lasts > 0.5 => round(*to, DROP_R),
                // Through a ring, towards its middle.
                Shot::Ring { at, r, hit, .. } => {
                    let d = (h - *at).len() - r;
                    (!hit && (0.0..0.9).contains(&d)).then(|| (*at - h).unit())
                }
                _ => None,
            };
            if out.is_some() {
                return out;
            }
        }
        None
    }

    pub fn want(&mut self, w: &World) -> Want {
        let mut out = Want::default();
        let h = &w.hero;
        self.wait = self.wait.saturating_sub(1);
        if w.phase == Phase::Choose {
            if let Some(g) = w.gifts.first() {
                out.go = w.isle.way(h.at, g.at);
            }
            return out;
        }
        let near = w
            .foes
            .iter()
            .filter(|f| f.alive())
            .min_by(|a, b| (a.at - h.at).len().total_cmp(&(b.at - h.at).len()));
        if let Some(way) = Bot::danger(w) {
            if self.wait == 0 {
                self.wait = 12;
                if self.rng.below(1000) >= self.slip {
                    // Not off the island.
                    let ok = |d: V2| w.isle.at(h.at + d * 3.0) == Square::Floor;
                    let side = v2(way.z, -way.x);
                    let to = [way, side, side * -1.0, way * -1.0]
                        .into_iter()
                        .find(|d| ok(*d));
                    out.go = to.unwrap_or(way);
                    out.dashed = to.is_some();
                    return out;
                }
            }
        }
        if let Some(f) = near {
            let d = f.at - h.at;
            let gap = d.len() - f.r();
            if gap > 1.2 {
                out.go = w.isle.way(h.at, f.at);
            }
            out.slash = gap < w.reach() + 0.6 && h.doing != Doing::Fall;
            out.burst = w.run.ink >= 100.0 && gap < 2.0;
        }
        out
    }
}
