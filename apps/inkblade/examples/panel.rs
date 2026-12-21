//! A model of the panel, to tune what is sent when: `panel <floor> <seconds> [folder]`.
//!
//! Every dot is driven by itself, a step each panel frame (12 ms), ten steps from white to
//! black. A new picture turns a dot around on its way (eros with `EROS_UPD_TURN`) or, on an
//! older system, once it has arrived. For each gap it tells how wrong the panel is on
//! average, against the game as it is at that moment. With a folder, the first way is
//! written there as PGM files, 25 a second, as an eye would see it.
use inkblade::bot::Bot;
use inkblade::pace::{rects, Sender, SMOOTH_MS, STEADY_MS};
use inkblade::raster::{Raster, COLS, H, N, TILE, W};
use inkblade::scene;
use inkblade::world::{Run, World};

const FRAME: u64 = 12;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (floor, secs): (u32, u64) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    for (gap, turn) in [
        (SMOOTH_MS, true),
        (STEADY_MS, true),
        (SMOOTH_MS, false),
        (STEADY_MS, false),
    ] {
        let mut run = Run::new(7);
        run.floor = floor;
        let (mut w, mut bot) = (World::new(run, 0.92), Bot::new(1, 200));
        let mut r = Raster::default();
        scene::room(&mut r, &w.isle, &w.pools);
        let mut changed = Vec::new();
        r.begin();
        scene::draw(&mut r, &w, None);
        r.finish(&mut changed);
        let mut sent = r.dots.clone(); // what the driver was told
        let mut level: Vec<i8> = sent.iter().map(|d| if *d == 0 { 0 } else { 10 }).collect();
        let mut way = sent.clone(); // where each dot is going
        let mut s = Sender::new(gap);
        let (mut wrong, mut moving, mut looks, mut updates, mut most) = (0u64, 0u64, 0u64, 0, 0);
        let mut shot = 0;
        for f in 0..secs * 1000 / FRAME {
            let now = f * FRAME;
            if now / 40 != (now + FRAME) / 40 {
                looks += 1;
                for _ in 0..2 {
                    let want = bot.want(&w);
                    w.step(&want);
                }
                if w.left() || w.over() {
                    break;
                }
                if std::mem::take(&mut w.stale) {
                    scene::room(&mut r, &w.isle, &w.pools);
                }
                r.begin();
                let pen = bot.drawing().map(|d| {
                    let line = w.plan(d);
                    scene::Pen {
                        cuts: w.cuts(&line),
                        line,
                    }
                });
                scene::draw(&mut r, &w, pen.as_ref());
                r.finish(&mut changed);
                changed.iter().for_each(|i| s.mark(*i));
                if let Some(out) = s.step(now) {
                    let mut v = rects(&out.tiles, s.most_rects(now));
                    v.extend(rects(&out.leave, s.most_rects(now)));
                    s.flying(v.len(), now);
                    updates += v.len();
                    most = most.max(v.len());
                    for i in out.tiles.into_iter().chain(out.leave) {
                        for y in 0..TILE {
                            let o = (i / COLS * TILE + y) * W + i % COLS * TILE;
                            sent[o..o + TILE].copy_from_slice(&r.dots[o..o + TILE]);
                        }
                    }
                }
                if gap == SMOOTH_MS && turn {
                    if let Some(dir) = a.get(3) {
                        let mut out = format!("P5 {W} {H} 255\n").into_bytes();
                        out.extend(level.iter().map(|l| (*l as u32 * 255 / 10) as u8));
                        std::fs::write(format!("{dir}/{shot:04}.pgm"), out).unwrap();
                        shot += 1;
                    }
                }
            }
            for i in 0..W * H {
                let there = level[i] == if way[i] == 0 { 0 } else { 10 };
                if turn || there {
                    way[i] = sent[i];
                }
                let goal = if way[i] == 0 { 0 } else { 10 };
                level[i] += (goal - level[i]).signum();
                let want = if r.dots[i] == 0 { 0 } else { 10 };
                wrong += (want - level[i]).unsigned_abs() as u64;
                moving += (goal != level[i]) as u64;
            }
        }
        let frames = (looks * 40 / FRAME).max(1);
        println!(
            "gap {gap} ms, {}: {:.0} dots wrong at a time, {:.0} on their way, {:.0} updates a second ({most} at most at once, {} tiles)",
            if turn { "turned around" } else { "waited for " },
            wrong as f32 / 10.0 / frames as f32,
            moving as f32 / frames as f32,
            updates as f32 * 1000.0 / (looks * 40) as f32,
            N
        );
    }
}
