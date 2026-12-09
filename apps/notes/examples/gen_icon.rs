//! Generates icon.png (128x128 grayscale): a notepad with lines and a pencil.
//! Run: cargo run -p rosie-notes --example gen_icon
fn main() {
    let (w, h) = (128usize, 128usize);
    let mut px = vec![255u8; w * h];
    let mut set = |x: i32, y: i32| {
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            px[y as usize * w + x as usize] = 0;
        }
    };
    let rect = |set: &mut dyn FnMut(i32, i32), x0: i32, y0: i32, x1: i32, y1: i32, t: i32| {
        for y in y0..=y1 {
            for x in x0..=x1 {
                if x < x0 + t || x > x1 - t || y < y0 + t || y > y1 - t {
                    set(x, y);
                }
            }
        }
    };
    // page
    rect(&mut set, 22, 14, 98, 114, 4);
    // text lines
    for (i, len) in [60, 60, 60, 40, 60, 30].iter().enumerate() {
        let y = 36 + i as i32 * 12;
        for x in 34..34 + len {
            set(x, y);
            set(x, y + 1);
        }
    }
    // spiral holes along the top edge
    for i in 0..5 {
        let cx = 36 + i * 14;
        for dy in -3..=3i32 {
            for dx in -3..=3i32 {
                if dx * dx + dy * dy <= 9 && dx * dx + dy * dy >= 4 {
                    set(cx + dx, 14 + dy);
                }
            }
        }
    }
    // pencil diagonal (thick line) at lower right
    for t in 0..46 {
        for k in -4..=4i32 {
            let edge = k == -4 || k == 4;
            let x = 118 - t + k;
            let y = 70 + t;
            if edge || t < 3 || t == 45 {
                set(x, y);
                set(x + 1, y);
            }
        }
    }
    let file = std::fs::File::create(concat!(env!("CARGO_MANIFEST_DIR"), "/icon.png")).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&px).unwrap();
}
