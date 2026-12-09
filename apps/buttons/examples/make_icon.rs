//! Regenerates icon.png in the current directory (run in apps/buttons):
//! `cargo run -p rosie-buttons --example make_icon`.
use std::fs::File;
use std::io::BufWriter;

fn main() {
    const N: usize = 128;
    let mut px = vec![255u8; N * N];
    let rect = |x0: usize, y0: usize, x1: usize, y1: usize, v: u8, px: &mut Vec<u8>| {
        for y in y0..y1 {
            for x in x0..x1 {
                px[y * N + x] = v;
            }
        }
    };
    // Device outline, a page key on each side, and a power key.
    rect(36, 12, 92, 116, 0, &mut px);
    rect(41, 17, 87, 83, 255, &mut px);
    rect(52, 92, 76, 108, 255, &mut px); // home pad
    rect(54, 94, 74, 106, 0, &mut px);
    rect(30, 40, 36, 56, 0, &mut px); // side keys
    rect(92, 40, 98, 56, 0, &mut px);
    rect(30, 64, 36, 80, 0, &mut px);
    rect(92, 64, 98, 80, 0, &mut px);
    // Arrows on screen: left and right.
    rect(48, 49, 80, 53, 0, &mut px);
    rect(48, 61, 80, 65, 0, &mut px);
    let mut enc = png::Encoder::new(BufWriter::new(File::create("icon.png").unwrap()), N as u32, N as u32);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&px).unwrap();
}
