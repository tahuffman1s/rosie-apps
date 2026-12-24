//! Run a game for a while and keep its picture: `cargo run --release --example shot --
//! game.gba out.ppm [frames]`. Prints how fast it ran.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (rom, out) = (&args[1], &args[2]);
    let frames: u32 = args.get(3).and_then(|f| f.parse().ok()).unwrap_or(120);
    let mut gba = inkboy_gba::Gba::new(std::fs::read(rom).unwrap(), None).unwrap();
    let start = std::time::Instant::now();
    for i in 0..frames {
        gba.run_frame(i + 1 == frames);
    }
    let took = start.elapsed().as_secs_f64();
    println!(
        "{frames} pictures in {took:.2} s: {:.1} times the console's speed",
        frames as f64 / 59.73 / took
    );
    if let Ok(at) = std::env::var("INKBOY_PEEK") {
        let at = u32::from_str_radix(at.trim_start_matches("0x"), 16).unwrap();
        println!("{:08x} {:08x}", gba.peek(at), gba.peek(at + 4));
    }
    let mut ppm = format!("P6 {} {} 31\n", inkboy_gba::W, inkboy_gba::H).into_bytes();
    for c in gba.frame() {
        ppm.extend_from_slice(&[
            (c & 31) as u8,
            ((c >> 5) & 31) as u8,
            ((c >> 10) & 31) as u8,
        ]);
    }
    std::fs::write(out, ppm).unwrap();
}
