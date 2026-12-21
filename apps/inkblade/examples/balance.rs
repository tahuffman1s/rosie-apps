//! How far bots of different attention get: `balance [runs]`.
use inkblade::bot::Bot;
use inkblade::world::{Run, World, DT};

fn main() {
    let runs: u32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(60);
    for pace in [0.72, 0.92, 1.15] {
        for slip in [50, 300, 600, 900] {
            let mut floors = Vec::new();
            let (mut time, mut cleared, mut dodges, mut edge, mut combo) = (0.0, 0, 0, 0, 0);
            for seed in 0..runs {
                let mut w = World::new(Run::new(seed), pace);
                let mut bot = Bot::new(seed, slip);
                while !w.over() && w.run.floor <= 40 && w.time < 240.0 {
                    let want = bot.want(&w);
                    w.step(&want);
                    if w.left() {
                        time += w.time;
                        cleared += 1;
                        dodges += w.dodges;
                        edge += w.over_edge;
                        combo = combo.max(w.best_combo);
                        w = w.next();
                    }
                }
                if w.time >= 240.0 {
                    println!(
                        "  seed {seed} stuck on floor {} for {} steps",
                        w.run.floor,
                        w.time / DT
                    );
                }
                floors.push(w.run.floor);
            }
            floors.sort();
            let n = floors.len();
            println!(
                "pace {pace} slip {slip}: floor {} / {} / {} (worst, middle, best); {:.0} s, {:.1} close calls and {:.1} over the edge a floor; {combo} hits in a row",
                floors[0], floors[n / 2], floors[n - 1],
                time / cleared.max(1) as f32, dodges as f32 / cleared.max(1) as f32, edge as f32 / cleared.max(1) as f32
            );
        }
    }
}
