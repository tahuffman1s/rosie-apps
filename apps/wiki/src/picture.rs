//! Pictures of an article as grey images: PNG, JPEG, WebP, and SVG for formulas.

use rosie_app::rosie_ui::canvas::GreyImage;

/// Largest side a decoded picture is kept at (the page is 745 px wide).
const MAX_SIDE: u32 = 1100;

fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000) as u8
}

/// A transparent pixel is drawn on white paper.
fn over(v: u8, a: u8) -> u8 {
    ((v as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8
}

fn checked(w: u32, h: u32, pixels: Vec<u8>) -> Option<GreyImage> {
    (w > 0 && h > 0 && pixels.len() == w as usize * h as usize).then_some(GreyImage {
        width: w,
        height: h,
        pixels,
    })
}

fn jpeg(bytes: &[u8]) -> Option<GreyImage> {
    let mut d = jpeg_decoder::Decoder::new(bytes);
    d.read_info().ok()?;
    let _ = d.scale(MAX_SIDE as u16, MAX_SIDE as u16);
    let px = d.decode().ok()?;
    let info = d.info()?;
    let pixels: Vec<u8> = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => px,
        jpeg_decoder::PixelFormat::RGB24 => {
            px.chunks_exact(3).map(|p| luma(p[0], p[1], p[2])).collect()
        }
        _ => return None,
    };
    checked(info.width as u32, info.height as u32, pixels)
}

fn png(bytes: &[u8]) -> Option<GreyImage> {
    let mut d =
        png::Decoder::new_with_limits(std::io::Cursor::new(bytes), png::Limits { bytes: 64 << 20 });
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let pixels: Vec<u8> = match info.color_type {
        png::ColorType::Grayscale => data.to_vec(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).map(|p| over(p[0], p[1])).collect(),
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .map(|p| luma(p[0], p[1], p[2]))
            .collect(),
        png::ColorType::Rgba => data
            .chunks_exact(4)
            .map(|p| over(luma(p[0], p[1], p[2]), p[3]))
            .collect(),
        png::ColorType::Indexed => return None,
    };
    checked(info.width, info.height, pixels)
}

fn webp(bytes: &[u8]) -> Option<GreyImage> {
    let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (w, h) = d.dimensions();
    if w as u64 * h as u64 > 40_000_000 {
        return None;
    }
    let mut buf = vec![0u8; d.output_buffer_size()?];
    d.read_image(&mut buf).ok()?;
    let pixels: Vec<u8> = if d.has_alpha() {
        buf.chunks_exact(4)
            .map(|p| over(luma(p[0], p[1], p[2]), p[3]))
            .collect()
    } else {
        buf.chunks_exact(3)
            .map(|p| luma(p[0], p[1], p[2]))
            .collect()
    };
    checked(w, h, pixels)
}

/// An SVG (a formula) drawn `w` x `h` px. Rosie's renderer fits a picture into a square;
/// the part that is the picture is cut out of it.
fn svg(bytes: &[u8], w: u32, h: u32) -> Option<GreyImage> {
    let side = w.max(h).clamp(1, 2048);
    let sq = rosie_app::rosie_ui::svg::render_grey(bytes, side)?;
    let (w, h) = (w.min(side), h.min(side));
    let (x0, y0) = ((side - w) / 2, (side - h) / 2);
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for y in y0..y0 + h {
        pixels
            .extend_from_slice(&sq.pixels[(y * side + x0) as usize..(y * side + x0 + w) as usize]);
    }
    checked(w, h, pixels)
}

/// Shrink to at most `max` on its longer side by averaging.
fn shrink(img: GreyImage, max: u32) -> GreyImage {
    let side = img.width.max(img.height);
    if side <= max {
        return img;
    }
    let (w, h) = (
        (img.width as u64 * max as u64 / side as u64).max(1) as u32,
        (img.height as u64 * max as u64 / side as u64).max(1) as u32,
    );
    let mut out = vec![0u8; (w * h) as usize];
    for y in 0..h {
        let (y0, y1) = (
            y * img.height / h,
            ((y + 1) * img.height).div_ceil(h).min(img.height),
        );
        for x in 0..w {
            let (x0, x1) = (
                x * img.width / w,
                ((x + 1) * img.width).div_ceil(w).min(img.width),
            );
            let (mut sum, mut n) = (0u32, 0u32);
            for yy in y0..y1.max(y0 + 1) {
                for xx in x0..x1.max(x0 + 1) {
                    sum += img.pixels[(yy * img.width + xx) as usize] as u32;
                    n += 1;
                }
            }
            out[(y * w + x) as usize] = (sum / n.max(1)) as u8;
        }
    }
    GreyImage {
        width: w,
        height: h,
        pixels: out,
    }
}

/// Decode a picture file. `w` x `h` is the size it will be drawn at (an SVG is drawn at it).
pub fn decode(bytes: &[u8], w: u32, h: u32) -> Option<GreyImage> {
    let img = if bytes.starts_with(&[0xff, 0xd8]) {
        jpeg(bytes)
    } else if bytes.starts_with(b"\x89PNG") {
        png(bytes)
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        webp(bytes)
    } else if bytes.iter().take(512).any(|b| *b == b'<') {
        return svg(bytes, w, h);
    } else {
        None
    }?;
    Some(shrink(img, MAX_SIDE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_is_cut_to_its_shape() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20ex" height="5ex" viewBox="0 0 200 50"><rect x="0" y="0" width="200" height="50" fill="currentColor"/></svg>"#;
        let g = decode(svg, 120, 30).unwrap();
        assert_eq!((g.width, g.height), (120, 30));
        assert!(
            g.pixels.iter().all(|p| *p < 40),
            "all of it is the black bar"
        );
        assert!(decode(b"not a picture", 10, 10).is_none());
    }

    #[test]
    fn png_and_shrink() {
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, 4, 2);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            let mut px = Vec::new();
            for i in 0..8u8 {
                px.extend([0, 0, 0, if i < 4 { 255 } else { 0 }]);
            }
            w.write_image_data(&px).unwrap();
        }
        let g = decode(&out, 4, 2).unwrap();
        assert_eq!((g.width, g.height), (4, 2));
        assert_eq!(g.pixels, vec![0, 0, 0, 0, 255, 255, 255, 255]);
        let big = GreyImage {
            width: 4000,
            height: 1000,
            pixels: vec![100; 4_000_000],
        };
        let s = shrink(big, MAX_SIDE);
        assert_eq!((s.width, s.height), (1100, 275));
        assert!(s.pixels.iter().all(|p| *p == 100));
    }
}
