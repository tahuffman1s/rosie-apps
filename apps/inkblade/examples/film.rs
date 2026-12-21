//! Pictures of a game played by the bot, as PGM files: `film <folder> <floor> <seconds>`.
use inkblade::bot::Bot;
use inkblade::raster::{Raster, H, W};
use inkblade::scene;
use inkblade::world::{Run, World};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (dir, floor, secs) = (&a[1], a[2].parse().unwrap(), a[3].parse::<f32>().unwrap());
    let save = |r: &Raster, n: usize| {
        let mut out = format!("P5 {W} {H} 255\n").into_bytes();
        out.extend(&r.dots);
        std::fs::write(format!("{dir}/{n:04}.pgm"), out).unwrap();
    };
    let mut r = Raster::default();
    if floor == 0 {
        scene::title(&mut r);
        return save(&r, 0);
    }
    let mut run = Run::new(7);
    run.floor = floor;
    let mut w = World::new(run, 1.0);
    let mut bot = Bot::new(1, 100);
    scene::room(&mut r, &w.isle, &w.pools);
    let mut changed = Vec::new();
    let (mut tiles, mut most) = (0, 0);
    let n = (secs * 25.0) as usize;
    let mut spent = std::time::Duration::ZERO;
    for k in 0..n {
        for _ in 0..2 {
            let want = bot.want(&w);
            w.step(&want);
        }
        let t = std::time::Instant::now();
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
        spent += t.elapsed();
        if k > 0 {
            tiles += changed.len();
            most = most.max(changed.len());
        }
        save(&r, k);
    }
    eprintln!(
        "{n} pictures, {:.0} tiles of 1920 change in one, {most} at most; {:.2} ms to draw; hp {} {:?}",
        tiles as f32 / n as f32,
        spent.as_secs_f32() * 1000.0 / n as f32,
        w.run.hp,
        w.phase
    );
}
