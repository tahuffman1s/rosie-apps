//! Regenerate icon.png: `cargo test -p rosie-terminal --test icon -- --ignored`

fn line(px: &mut [u8], x0: i32, y0: i32, x1: i32, y1: i32, t: i32) {
    let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
    for i in 0..=n {
        let x = x0 + (x1 - x0) * i / n;
        let y = y0 + (y1 - y0) * i / n;
        for dy in -t / 2..=t / 2 {
            for dx in -t / 2..=t / 2 {
                px[((y + dy) * 128 + x + dx) as usize] = 0;
            }
        }
    }
}

#[test]
#[ignore]
fn make_icon() {
    let mut px = vec![255u8; 128 * 128];
    // window frame, title bar rule
    for (a, b, c, d) in [(12, 20, 116, 20), (116, 20, 116, 108), (116, 108, 12, 108), (12, 108, 12, 20), (12, 40, 116, 40)] {
        line(&mut px, a, b, c, d, 6);
    }
    // prompt ">" and cursor block
    line(&mut px, 28, 56, 48, 70, 6);
    line(&mut px, 48, 70, 28, 84, 6);
    for y in 82..92 {
        for x in 58..84 {
            px[y * 128 + x] = 0;
        }
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/icon.png");
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut enc = png::Encoder::new(f, 128, 128);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&px).unwrap();
}
