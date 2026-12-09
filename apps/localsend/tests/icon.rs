//! Regenerates icon.png: `cargo test -p rosie-localsend --test icon -- --ignored`.
//! A document with a folded corner, an arrow leaving it and two signal arcs.

const N: usize = 128;

struct Canvas(Vec<u8>);

impl Canvas {
    fn dot(&mut self, x: i32, y: i32) {
        for dy in -2..=2 {
            for dx in -2..=2 {
                let (a, b) = (x + dx, y + dy);
                if (0..N as i32).contains(&a) && (0..N as i32).contains(&b) {
                    self.0[b as usize * N + a as usize] = 0;
                }
            }
        }
    }
    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for i in 0..=n {
            self.dot(x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n);
        }
    }
    fn arc(&mut self, cx: f32, cy: f32, r: f32, from: f32, to: f32) {
        let mut a = from;
        while a <= to {
            let t = a.to_radians();
            self.dot((cx + r * t.cos()).round() as i32, (cy - r * t.sin()).round() as i32);
            a += 0.5;
        }
    }
}

#[test]
#[ignore]
fn make_icon() {
    let mut c = Canvas(vec![255u8; N * N]);
    for (a, b, d, e) in [
        (22, 18, 22, 110), (22, 110, 70, 110), (22, 18, 52, 18), (52, 18, 72, 38), (72, 38, 72, 58),
        (52, 18, 52, 38), (52, 38, 72, 38), (34, 62, 60, 62), (34, 76, 60, 76),
        (60, 92, 104, 92), (104, 92, 90, 78), (104, 92, 90, 106),
    ] {
        c.line(a, b, d, e);
    }
    for r in [18.0, 32.0] {
        c.arc(78.0, 38.0, r + 10.0, -20.0, 60.0);
    }
    let f = std::fs::File::create(concat!(env!("CARGO_MANIFEST_DIR"), "/icon.png")).unwrap();
    let mut enc = png::Encoder::new(f, N as u32, N as u32);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&c.0).unwrap();
}
