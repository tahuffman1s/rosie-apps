//! Render sample text in a font file to a grey image for previews.

use crate::catalog::Family;
use cosmic_text::{
    fontdb, Attrs, Buffer, Family as CFamily, FontSystem, Metrics, Shaping, SwashCache,
    SwashContent, Wrap,
};
use rosie_app::rosie_ui::canvas::GreyImage;
use std::path::Path;
use std::sync::Arc;

type Data = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// Render from a font file (memory-mapped, not copied). `None` if the font cannot be read or
/// nothing was inked.
pub fn render(font: &Path, text: &str, px: f32, width: u32, max_height: u32) -> Option<GreyImage> {
    let file = std::fs::File::open(font).ok()?;
    // SAFETY: read-only map of a font file; the app does not modify it while rendering.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    draw(Arc::new(map), text, px, width, max_height)
}

pub fn render_bytes(
    font: &[u8],
    text: &str,
    px: f32,
    width: u32,
    max_height: u32,
) -> Option<GreyImage> {
    draw(Arc::new(font.to_vec()), text, px, width, max_height)
}

/// Decode a family's embedded PNG preview into a grey image.
pub fn decode_preview(f: &Family) -> Option<GreyImage> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(f.preview.as_ref()?.trim())
        .ok()?;
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let (w, h) = (info.width, info.height);
    let n = (w * h) as usize;
    let pixels = match info.color_type {
        png::ColorType::Grayscale => data.to_vec(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| ((p[0] as u32 * p[1] as u32 + 255 * (255 - p[1] as u32)) / 255) as u8)
            .collect(),
        png::ColorType::Rgb => {
            let rgba: Vec<u8> = data
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect();
            return Some(GreyImage::from_rgba(w, h, &rgba));
        }
        png::ColorType::Rgba => return Some(GreyImage::from_rgba(w, h, data)),
        png::ColorType::Indexed => return None,
    };
    (pixels.len() == n).then_some(GreyImage {
        width: w,
        height: h,
        pixels,
    })
}

fn snap(v: u8) -> u8 {
    ((v as u32 + 8) / 17 * 17).min(255) as u8
}

fn draw(data: Data, text: &str, px: f32, width: u32, max_height: u32) -> Option<GreyImage> {
    if width == 0 || max_height == 0 || px < 1.0 {
        return None;
    }
    let mut fs = FontSystem::new_with_fonts([fontdb::Source::Binary(data)]);
    let name = fs
        .db()
        .faces()
        .find(|f| matches!(f.source, fontdb::Source::Binary(_)))?
        .families
        .first()?
        .0
        .clone();
    let mut cache = SwashCache::new();
    let mut buf = Buffer::new(&mut fs, Metrics::new(px, (px * 1.3).max(1.0)));
    buf.set_wrap(Wrap::WordOrGlyph);
    buf.set_size(Some(width as f32), None);
    buf.set_text(
        text,
        &Attrs::new().family(CFamily::Name(&name)),
        Shaping::Advanced,
        None,
    );
    buf.shape_until_scroll(&mut fs, false);

    let (w, h) = (width as usize, max_height as usize);
    let mut pix = vec![255u8; w * h];
    let mut last_ink: Option<usize> = None;
    let runs: Vec<_> = buf
        .layout_runs()
        .map(|r| {
            (
                r.line_y,
                r.glyphs
                    .iter()
                    .map(|g| g.physical((0.0, 0.0), 1.0))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    for (line_y, glyphs) in runs {
        let oy = line_y.round() as i32;
        if oy as f32 - px > max_height as f32 {
            break;
        }
        for g in glyphs {
            let Some(img) = cache.get_image(&mut fs, g.cache_key).as_ref() else {
                continue;
            };
            let (gw, gh) = (img.placement.width as i32, img.placement.height as i32);
            let x0 = g.x + img.placement.left;
            let y0 = oy + g.y - img.placement.top;
            for yy in 0..gh {
                let y = y0 + yy;
                if y < 0 || y >= h as i32 {
                    continue;
                }
                for xx in 0..gw {
                    let x = x0 + xx;
                    if x < 0 || x >= w as i32 {
                        continue;
                    }
                    let i = (yy * gw + xx) as usize;
                    let cov = match img.content {
                        SwashContent::Mask => img.data[i] as u32,
                        SwashContent::SubpixelMask => {
                            (img.data[i * 3] as u32
                                + img.data[i * 3 + 1] as u32
                                + img.data[i * 3 + 2] as u32)
                                / 3
                        }
                        SwashContent::Color => {
                            let p = &img.data[i * 4..i * 4 + 4];
                            let luma =
                                (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
                            (255 - luma) * p[3] as u32 / 255
                        }
                    };
                    if cov == 0 {
                        continue;
                    }
                    let o = y as usize * w + x as usize;
                    pix[o] = (pix[o] as u32 * (255 - cov) / 255) as u8;
                    if pix[o] < 128 {
                        last_ink = Some(last_ink.map_or(y as usize, |l| l.max(y as usize)));
                    }
                }
            }
        }
    }
    let last = last_ink?;
    let height = (last + 3).min(h);
    pix.truncate(w * height);
    for p in pix.iter_mut() {
        *p = snap(*p);
    }
    Some(GreyImage {
        width,
        height: height as u32,
        pixels: pix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_bitter() {
        let Some(p) = crate::testutil::bitter() else {
            return;
        };
        let img = render(
            &p,
            "Sphinx of black quartz, judge my vow. Hamburgefonstiv",
            28.0,
            300,
            200,
        )
        .unwrap();
        assert_eq!(img.width, 300);
        assert!(img.height > 20 && img.height <= 200);
        assert_eq!(img.pixels.len(), (img.width * img.height) as usize);
        assert!(img.pixels.iter().any(|&p| p < 64), "no dark pixels");
        assert!(
            img.pixels.iter().all(|&p| p % 17 == 0),
            "greys not snapped to 16 levels"
        );
        // Wrapped onto several lines, so taller than one line.
        assert!(img.height as f32 > 28.0 * 1.5);
        let bytes = std::fs::read(&p).unwrap();
        let b = render_bytes(&bytes, "Hi", 20.0, 100, 50).unwrap();
        assert!(b.height <= 50);
        assert!(render(&p, "   ", 20.0, 100, 50).is_none());
        assert!(render(Path::new("/nonexistent.ttf"), "x", 20.0, 100, 50).is_none());
    }

    #[test]
    fn preview_decodes() {
        use base64::Engine;
        let mut png_bytes = vec![];
        {
            let mut e = png::Encoder::new(&mut png_bytes, 2, 2);
            e.set_color(png::ColorType::Grayscale);
            e.set_depth(png::BitDepth::Eight);
            e.write_header()
                .unwrap()
                .write_image_data(&[0, 85, 170, 255])
                .unwrap();
        }
        let mut f: Family = serde_json::from_value(serde_json::json!({"id":"a","name":"A","category":"mono","licence":"x",
          "licence_file":{"file":"A-LICENSE.txt","url":"https://x","sha256":"0","size":1},"files":[]})).unwrap();
        f.preview = Some(base64::engine::general_purpose::STANDARD.encode(&png_bytes));
        let img = decode_preview(&f).unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(img.pixels, [0, 85, 170, 255]);
        f.preview = Some("!!!".into());
        assert!(decode_preview(&f).is_none());
    }
}
