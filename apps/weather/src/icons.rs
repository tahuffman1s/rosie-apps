//! Weather glyphs: original outlined line art in the style of the app tiles (24-unit viewBox,
//! round caps and joins, like Heroicons outline). Drawn as SVG through `rosie_ui::svg`,
//! rasterised once per (glyph, size) and kept.

use rosie_app::rosie_ui::canvas::{Canvas, GreyImage};
use rosie_app::rosie_ui::svg::render_grey;
use rosie_app::rosie_ui::Rect;
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    ClearDay,
    ClearNight,
    PartlyCloudyDay,
    PartlyCloudyNight,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    HeavyRain,
    FreezingRain,
    Sleet,
    Snow,
    Thunder,
    /// Small metric icons next to values.
    Wind,
    Humidity,
    Sunrise,
    Sunset,
    Thermometer,
    Umbrella,
    /// Code we do not know.
    Unknown,
}

const ALL: [Glyph; 20] = [
    Glyph::ClearDay,
    Glyph::ClearNight,
    Glyph::PartlyCloudyDay,
    Glyph::PartlyCloudyNight,
    Glyph::Cloudy,
    Glyph::Fog,
    Glyph::Drizzle,
    Glyph::Rain,
    Glyph::HeavyRain,
    Glyph::FreezingRain,
    Glyph::Sleet,
    Glyph::Snow,
    Glyph::Thunder,
    Glyph::Wind,
    Glyph::Humidity,
    Glyph::Sunrise,
    Glyph::Sunset,
    Glyph::Thermometer,
    Glyph::Umbrella,
    Glyph::Unknown,
];

/// Every variant, in declaration order.
pub fn all() -> &'static [Glyph] {
    &ALL
}

/// Line weight (in 24-unit viewBox units) that stays legible at `px` pixels.
pub fn stroke_for(px: u32) -> f32 {
    match px {
        0..=47 => 2.0,
        48..=119 => 1.8,
        _ => 1.5,
    }
}

/// The cloud silhouette (bounding box about x 3..20.5, y 2.5..15 before scaling), moved by
/// (dx, dy) after scaling by s. White fill so it hides what sits behind it.
fn cloud(s: f32, dx: f32, dy: f32) -> String {
    let p = |x: f32, y: f32| format!("{:.2} {:.2}", dx + s * x, dy + s * y);
    format!(
        "<path fill=\"#fff\" d=\"M{} A{r1:.2} {r1:.2} 0 0 1 {} A{r2:.2} {r2:.2} 0 0 1 {} A{r3:.2} {r3:.2} 0 0 1 {}Z\"/>",
        p(7.0, 15.0),
        p(7.0, 7.0),
        p(17.0, 8.0),
        p(17.0, 15.0),
        r1 = 4.0 * s,
        r2 = 5.0 * s,
        r3 = 3.5 * s,
    )
}

fn cloud_top() -> String {
    cloud(1.0, 0.0, 0.0)
}

/// A sun: circle plus the rays whose index (0 = up, clockwise in 45 degree steps) is listed.
fn sun(cx: f32, cy: f32, r: f32, r_in: f32, r_out: f32, rays: &[usize]) -> String {
    let mut d = format!("<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\"/><path d=\"");
    for &i in rays {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4;
        let (sn, cs) = a.sin_cos();
        let _ = write!(
            d,
            "M{:.2} {:.2}L{:.2} {:.2}",
            cx + r_in * sn,
            cy - r_in * cs,
            cx + r_out * sn,
            cy - r_out * cs
        );
    }
    d.push_str("\"/>");
    d
}

const MOON: &str = "M13.2 4.29A8.5 8.5 0 1 0 17.96 17.38A7 7 0 0 1 13.2 4.29Z";

/// Slanted rain streak whose top is at (x, y).
fn streak(x: f32, y: f32, len: f32) -> String {
    format!("M{x} {y}l{:.2} {:.2}", -len * 0.3, len * 0.954)
}

/// Six-spoke snow flake centred at (x, y).
fn flake(x: f32, y: f32, r: f32) -> String {
    let h = r * 0.866;
    let v = r * 0.5;
    format!(
        "M{x} {:.2}V{:.2}M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}",
        y - r,
        y + r,
        x - h,
        y - v,
        x + h,
        y + v,
        x - h,
        y + v,
        x + h,
        y - v
    )
}

fn body(g: Glyph, stroke: f32) -> String {
    let fw = stroke * 0.75;
    match g {
        Glyph::ClearDay => sun(12.0, 12.0, 4.2, 7.4, 10.0, &[0, 1, 2, 3, 4, 5, 6, 7]),
        Glyph::ClearNight => format!("<path d=\"{MOON}\"/>"),
        Glyph::PartlyCloudyDay => format!(
            "{}{}",
            sun(9.0, 9.0, 3.6, 6.0, 7.9, &[0, 1, 6, 7, 5]),
            cloud(0.8, 5.6, 9.0)
        ),
        Glyph::PartlyCloudyNight => format!(
            "<path transform=\"translate(0.5 0.5) scale(0.6)\" stroke-width=\"3\" d=\"{MOON}\"/>{}",
            cloud(0.8, 5.6, 9.0)
        ),
        Glyph::Cloudy => cloud(1.15, 12.0 - 11.75 * 1.15, 12.0 - 8.75 * 1.15),
        Glyph::Fog => format!(
            "{}<path d=\"M5 18.5h14M8 22h11\"/>",
            cloud(1.0, 0.0, -0.5)
        ),
        Glyph::Drizzle => format!(
            "{}<path d=\"{}{}{}{}{}\"/>",
            cloud_top(),
            streak(8.0, 17.5, 1.8),
            streak(12.5, 17.5, 1.8),
            streak(17.0, 17.5, 1.8),
            streak(10.5, 21.0, 1.8),
            streak(15.0, 21.0, 1.8)
        ),
        Glyph::Rain => format!(
            "{}<path d=\"{}{}{}\"/>",
            cloud_top(),
            streak(8.5, 17.5, 4.0),
            streak(12.5, 17.5, 4.0),
            streak(16.5, 17.5, 4.0)
        ),
        Glyph::HeavyRain => format!(
            "{}<path d=\"{}{}{}{}\"/>",
            cloud(1.0, 0.0, -1.0),
            streak(7.5, 16.5, 6.0),
            streak(11.5, 16.5, 6.0),
            streak(15.5, 16.5, 6.0),
            streak(19.5, 16.5, 6.0)
        ),
        Glyph::FreezingRain => format!(
            "{}<path d=\"{}{}\"/><path stroke-width=\"{fw}\" d=\"{}\"/>",
            cloud_top(),
            streak(7.5, 17.5, 4.0),
            streak(12.5, 17.5, 4.0),
            flake(17.8, 19.6, 2.5)
        ),
        Glyph::Sleet => format!(
            "{}<path d=\"{}{}\"/><path stroke-width=\"{fw}\" d=\"{}\"/>",
            cloud_top(),
            streak(8.0, 17.5, 4.0),
            streak(18.5, 17.5, 4.0),
            flake(13.2, 19.6, 2.5)
        ),
        Glyph::Snow => format!(
            "{}<path stroke-width=\"{fw}\" d=\"{}{}{}\"/>",
            cloud_top(),
            flake(6.8, 19.6, 2.4),
            flake(12.0, 19.6, 2.4),
            flake(17.2, 19.6, 2.4)
        ),
        Glyph::Thunder => format!(
            "{}<path d=\"M13.5 16L9.5 20H14.5L11 23.2\"/>",
            cloud_top()
        ),
        Glyph::Wind => "<path d=\"M3 9h11a2.8 2.8 0 1 0-2.8-2.8M3 14h15.5a3 3 0 1 1-3 3M3 18.5h8\"/>".into(),
        Glyph::Humidity => "<path d=\"M12 3C12 3 5.5 10.2 5.5 14.5a6.5 6.5 0 0 0 13 0C18.5 10.2 12 3 12 3Z\"/>".into(),
        Glyph::Sunrise => "<path d=\"M2.5 19H21.5M7.5 19a4.5 4.5 0 0 1 9 0M12 11V4.5M9.3 7.2L12 4.5l2.7 2.7M5.8 13.3L4.2 11.7M18.2 13.3l1.6-1.6\"/>".into(),
        Glyph::Sunset => "<path d=\"M2.5 19H21.5M7.5 19a4.5 4.5 0 0 1 9 0M12 4.5V11M9.3 8.3L12 11l2.7-2.7M5.8 13.3L4.2 11.7M18.2 13.3l1.6-1.6\"/>".into(),
        Glyph::Thermometer => "<path d=\"M10 14.04V5a2 2 0 0 1 4 0v9.04a4 4 0 1 1-4 0ZM12 10.5v7\"/>".into(),
        Glyph::Umbrella => "<path d=\"M3 12.5a9 9 0 0 1 18 0 3 3 0 0 1-6 0 3 3 0 0 1-6 0 3 3 0 0 1-6 0ZM12 3.5V2M12 12.5v6.5a2.2 2.2 0 0 1-4.4 0\"/>".into(),
        Glyph::Unknown => format!(
            "{}<path d=\"M10 9.4a2.1 2.1 0 1 1 3 1.9c-.7.4-1 .8-1 1.6\"/><path d=\"M12 15.2h.01\"/>",
            cloud(1.0, 0.0, 2.0)
        ),
    }
}

/// A complete SVG document for `g` (24x24 viewBox, black strokes on transparent).
pub fn svg(g: Glyph, stroke: f32) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" width=\"24\" height=\"24\">\
<g fill=\"none\" stroke=\"#000\" stroke-width=\"{stroke}\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{}</g></svg>",
        body(g, stroke)
    )
}

/// Glyph rasters, made once per (glyph, size).
#[derive(Default)]
pub struct GlyphCache {
    images: HashMap<(Glyph, u32), Option<GreyImage>>,
}

impl GlyphCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw `g` centred in `r`, as a square of side min(w, h).
    pub fn draw(&mut self, c: &mut Canvas, g: Glyph, r: Rect) {
        let side = r.w.min(r.h);
        if side == 0 {
            return;
        }
        let img = self
            .images
            .entry((g, side))
            .or_insert_with(|| render_grey(svg(g, stroke_for(side)).as_bytes(), side));
        if let Some(img) = img {
            let x = r.x + (r.w - side) as i32 / 2;
            let y = r.y + (r.h - side) as i32 / 2;
            c.draw_image(img, Rect::new(x, y, side, side));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_renders_with_sane_coverage() {
        for &g in all() {
            for px in [32u32, 56, 160] {
                let img = render_grey(svg(g, stroke_for(px)).as_bytes(), px)
                    .unwrap_or_else(|| panic!("{g:?} at {px}"));
                let dark = img.pixels.iter().filter(|&&p| p < 128).count();
                let total = img.pixels.len();
                assert!(dark > total / 50, "{g:?} at {px} nearly blank ({dark})");
                assert!(dark < total * 2 / 5, "{g:?} at {px} mostly dark ({dark})");
            }
        }
    }

    #[test]
    fn svg_has_no_text() {
        for &g in all() {
            let s = svg(g, 1.5);
            assert!(!s.contains("<text"), "{g:?}");
            assert!(s.contains("viewBox=\"0 0 24 24\""));
        }
    }

    #[test]
    fn all_lists_every_variant_once() {
        let mut v: Vec<_> = all().iter().map(|g| format!("{g:?}")).collect();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), 20);
    }

    #[test]
    fn cache_draws_centred() {
        let mut c = Canvas::new(100, 60);
        let mut cache = GlyphCache::new();
        cache.draw(&mut c, Glyph::Rain, Rect::new(0, 0, 100, 60));
        assert!(c.pixels.iter().any(|&p| p < 128));
        assert!(c.pixels[..40].iter().all(|&p| p == 255)); // left margin untouched
    }
}
