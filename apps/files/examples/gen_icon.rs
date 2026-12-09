//! Regenerates icon.png: `cargo run -p rosie-files --example gen_icon` (needs dev-deps).
use std::io::BufWriter;

fn main() {
    const N: usize = 128;
    let mut px = vec![255u8; N * N];
    let mut rect = |x0: usize, y0: usize, x1: usize, y1: usize, t: usize| {
        // outline rectangle, thickness t
        for y in y0..=y1 {
            for x in x0..=x1 {
                if x < x0 + t || x + t > x1 || y < y0 + t || y + t > y1 {
                    px[y * N + x] = 0;
                }
            }
        }
    };
    rect(14, 40, 114, 104, 5); // folder body
    rect(14, 24, 58, 44, 5); // tab
    let mut line = |y: usize| {
        for x in 30..98 {
            for dy in 0..4 {
                px[(y + dy) * N + x] = 0;
            }
        }
    };
    line(62);
    line(76);
    line(90);
    let f = BufWriter::new(std::fs::File::create("apps/files/icon.png").unwrap());
    let mut e = png::Encoder::new(f, N as u32, N as u32);
    e.set_color(png::ColorType::Grayscale);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&px).unwrap();
}
