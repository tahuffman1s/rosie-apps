//! How long a picture takes drawn against only run: `drawtime game.gba [pictures]`.
use inkboy_gba::Gba;

fn main() {
    let mut args = std::env::args().skip(1);
    let rom = std::fs::read(args.next().expect("a game")).unwrap();
    let n: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(600);
    for draw in [false, true, false, true] {
        let mut gba = Gba::new(rom.clone(), None).unwrap();
        gba.interpret();
        gba.draw_aside(false);
        for _ in 0..40 {
            gba.run_frame(false);
        }
        let t = std::time::Instant::now();
        for _ in 0..n {
            gba.run_frame(draw);
        }
        println!(
            "{} {:.3} ms a picture",
            if draw { "drawn" } else { "run  " },
            t.elapsed().as_secs_f64() * 1000.0 / n as f64
        );
    }
}
