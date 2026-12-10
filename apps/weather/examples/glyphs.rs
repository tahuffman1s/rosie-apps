//! Contact sheet of every weather glyph at 160, 56 and 32 px (binary PGM, P5).
//! `cargo run -p rosie-weather --example glyphs -- /path/glyphs.pgm`

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::Rect;
use rosie_weather::icons::{all, svg, Glyph, GlyphCache};

fn main() -> std::io::Result<()> {
    let out = std::env::args()
        .nth(1)
        .expect("usage: glyphs <out.pgm> | --svg");
    if out == "--svg" {
        // Print the partly-cloudy-day SVG (used to derive the store tile).
        println!("{}", svg(Glyph::PartlyCloudyDay, 1.5));
        return Ok(());
    }
    let cols = 5u32;
    let rows = all().len().div_ceil(cols as usize) as u32;
    let (cw, ch) = (230u32, 240u32);
    let mut c = Canvas::new(cols * cw, rows * ch);
    let mut cache = GlyphCache::new();
    for (i, &g) in all().iter().enumerate() {
        let (x, y) = ((i as u32 % cols) * cw, (i as u32 / cols) * ch);
        cache.draw(&mut c, g, Rect::new(x as i32 + 35, y as i32 + 10, 160, 160));
        cache.draw(&mut c, g, Rect::new(x as i32 + 25, y as i32 + 180, 56, 56));
        cache.draw(&mut c, g, Rect::new(x as i32 + 100, y as i32 + 192, 32, 32));
        cache.draw(&mut c, g, Rect::new(x as i32 + 150, y as i32 + 192, 32, 32));
    }
    let mut data = format!("P5\n{} {}\n255\n", c.width, c.height).into_bytes();
    data.extend_from_slice(&c.pixels);
    std::fs::write(out, data)
}
