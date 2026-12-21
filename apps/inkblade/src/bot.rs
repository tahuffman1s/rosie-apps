//! A plain player of the game, for tests and for filming it: lines through the nearest,
//! rings around those a line does not cut, a step out of a mark, and a page turned when
//! nobody is left on this side. `slip` times in a thousand it does not notice a mark.

use crate::isle::Square;
use crate::math::{v2, Rng, V2};
use crate::world::{
    Doing, Kind, Mood, Phase, Shot, Want, World, DIVE_R, DROP_R, GREAT_R, LEAP_R, SLAM_R,
};

pub struct Bot {
    rng: Rng,
    slip: usize,
    /// It thinks again in this many steps.
    wait: u32,
    /// What it is drawing, and how much of it is on the paper.
    line: Vec<V2>,
    drawn: usize,
}

impl Bot {
    pub fn new(seed: u32, slip: usize) -> Bot {
        Bot {
            rng: Rng::new(seed),
            slip,
            wait: 0,
            line: Vec::new(),
            drawn: 0,
        }
    }

    /// What the pen has drawn so far.
    pub fn drawing(&self) -> Option<&[V2]> {
        (!self.line.is_empty()).then(|| &self.line[..self.drawn.min(self.line.len())])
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
        for f in w.foes.iter().filter(|f| !f.under) {
            if !(f.mood == Mood::Strike || f.mood == Mood::Warn && f.part() > 0.4) {
                continue;
            }
            let out = match f.kind {
                Kind::Blot => round(f.aim, LEAP_R),
                Kind::Moth => round(f.aim, DIVE_R),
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
        w.shots.iter().find_map(|s| match s {
            Shot::Drop { to, t, lasts, .. } if t / lasts > 0.3 => round(*to, DROP_R),
            // Through a ring, towards its middle.
            Shot::Ring { at, r, hit, .. } => {
                let d = (h - *at).len() - r;
                (!hit && (0.0..1.2).contains(&d)).then(|| (*at - h).unit())
            }
            _ => None,
        })
    }

    fn think(&mut self, w: &World, want: &mut Want) {
        let h = w.hero.at;
        let safe = |p: V2| w.isle.at(p) == Square::Floor;
        if w.phase == Phase::Choose {
            if let Some(g) = w.gifts.first() {
                self.line = vec![g.at];
            }
            return;
        }
        if let Some(out) = Bot::danger(w) {
            if self.rng.below(1000) >= self.slip {
                let side = v2(out.z, -out.x);
                let to = [out, side, side * -1.0, out * -1.0]
                    .into_iter()
                    .map(|d| h + d * 1.9)
                    .find(|p| safe(*p));
                if let Some(p) = to {
                    want.line = Some(vec![p]);
                    return;
                }
            }
        }
        let mut here: Vec<_> = w.foes.iter().filter(|f| f.alive() && !f.under).collect();
        if here.is_empty() {
            want.turn = w.foes.iter().any(|f| f.alive());
            return;
        }
        here.sort_by(|a, b| (a.at - h).len().total_cmp(&(b.at - h).len()));
        let reach = w.ink / w.cost();
        // A ring around one that is hard to cut, or around two at once.
        let r = 1.35;
        for f in &here {
            let two = here.iter().filter(|o| (o.at - f.at).len() < 0.9).count() > 1;
            let hard = f.kind == Kind::Block || f.kind == Kind::Great;
            let r = if f.kind == Kind::Great { 1.6 } else { r };
            let need = (h - f.at).len() + 6.8 * r;
            // It begins and ends where there is floor.
            let near = (h - f.at).angle();
            let from = (0..16)
                .map(|k| near + ((k + 1) / 2) as f32 * 0.4 * if k % 2 == 0 { 1.0 } else { -1.0 })
                .find(|a| safe(f.at + V2::at_angle(*a) * r));
            if let (true, true, Some(a)) = (two || hard, need < reach && f.y < 0.4, from) {
                self.line = (0..=18)
                    .map(|k| f.at + V2::at_angle(a + k as f32 * 6.5 / 18.0) * r)
                    .collect();
                return;
            }
        }
        if reach < 7.0 {
            return;
        }
        let mut p = h;
        let mut left = reach - 1.0;
        let mut line = Vec::new();
        for f in here
            .iter()
            .filter(|f| f.kind != Kind::Block || w.ink > 95.0)
        {
            let d = f.at - p;
            if d.len() + 1.2 < left && line.len() < 4 {
                left -= d.len();
                line.push(f.at);
                p = f.at;
            }
        }
        if let Some(last) = line.last().copied() {
            let from = if line.len() > 1 {
                line[line.len() - 2]
            } else {
                h
            };
            let on = (last - from).unit();
            let ends = [1.3, 0.9, 0.0].map(|k| last + on * k);
            line.push(ends.into_iter().find(|p| safe(*p)).unwrap_or(h));
            // As a hand draws it: in short pieces.
            let mut a = h;
            for b in line {
                let n = ((b - a).len() / 0.4).ceil().max(1.0) as i32;
                self.line
                    .extend((1..=n).map(|k| a + (b - a) * (k as f32 / n as f32)));
                a = b;
            }
        }
    }

    pub fn want(&mut self, w: &World) -> Want {
        let mut want = Want::default();
        if !self.line.is_empty() {
            self.drawn += 1;
            if self.drawn >= self.line.len() {
                want.line = Some(std::mem::take(&mut self.line));
                self.drawn = 0;
            } else {
                want.pen = true;
            }
            return want;
        }
        self.wait = self.wait.saturating_sub(1);
        if self.wait == 0 && w.hero.doing == Doing::Stand && w.stop <= 0.0 {
            self.wait = 12;
            self.think(w, &mut want);
        }
        want
    }
}
