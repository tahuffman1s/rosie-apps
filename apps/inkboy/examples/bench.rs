//! How fast the core runs a game file: `cargo run --release -p rosie-inkboy --example bench -- game.gbc`.

use inkboy::core::GameBoy;
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("a game file");
    let rom = std::fs::read(path).expect("readable");
    for (name, draw) in [("drawing every frame", true), ("drawing none", false)] {
        let mut gb = GameBoy::new(rom.clone(), None).expect("a game");
        let t = Instant::now();
        let frames = 3000;
        for _ in 0..frames {
            gb.run_frame(draw);
        }
        let s = t.elapsed().as_secs_f64();
        println!(
            "{name}: {:.0} frames a second, {:.1} times real speed",
            frames as f64 / s,
            frames as f64 / s / 59.73
        );
    }
}
