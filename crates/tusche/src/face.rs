//! Fonts from files: BDF, PSF and (with the feature `truetype`) TrueType and OpenType.
//!
//! A [`Face`] is a font whose letters each have their own size and place, read from a
//! file. Whatever the file, a face is bitmaps in the end: a dot is ink or it is not, so
//! that text can go to the panel in its quickest mode. A TrueType font is turned into
//! bitmaps once, at the size asked for.
//!
//! - **BDF** ([`Face::from_bdf`]): the text format of the X bitmap fonts. Letters may be
//!   of any width.
//! - **PSF** ([`Face::from_psf`]): the Linux console's fonts, versions 1 and 2, with or
//!   without their table of characters.
//! - **TrueType** ([`Face::from_ttf`]): outlines, fitted to the dots (hinted) and cut to
//!   black and white, with thin strokes kept whole; and, for text that stands still, the
//!   same letters with smooth edges in greys.
//!
//! Draw with [`Canvas::print`](crate::Canvas::print). The built-in font of square dots is
//! [`Font`](crate::Font), which has its own, simpler drawing.

#[allow(unused_imports)]
use crate::prelude::*;

use core::fmt;

/// One letter of a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// Its bitmap's size.
    pub w: usize,
    pub h: usize,
    /// Where the bitmap's left edge is from the pen, and its top edge above the line.
    pub left: i32,
    pub top: i32,
    /// How far the pen moves on.
    pub advance: i32,
    at: usize,
    /// Where its coverage is, for a face that has it.
    soft: Option<usize>,
    /// How far the pen moves on in text with smooth edges, which is the letter as the
    /// font draws it and not fitted to the dots.
    pub smooth_advance: i32,
}

/// A font read from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Face {
    ascent: i32,
    descent: i32,
    /// By character, in order.
    glyphs: Vec<(char, Glyph)>,
    /// Every bitmap's rows, each row whole bytes, the left dot in the highest bit.
    bits: Vec<u8>,
    /// The glyph for a character the face does not have.
    missing: Option<Glyph>,
    /// How much of each dot the outline covers (0 to 255), a byte a dot, for faces cut
    /// from outlines: for text in greys.
    cover: Vec<u8>,
    /// Pairs of letters that stand nearer or further than their advances say, and by
    /// how many dots; in order.
    kerns: Vec<((char, char), i32)>,
}

/// Why a font could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontError(pub String);

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "the font could not be read: {}", self.0)
    }
}

impl core::error::Error for FontError {}

fn bad<T>(why: impl Into<String>) -> Result<T, FontError> {
    Err(FontError(why.into()))
}

/// What a gzip file holds, to at most 16 MiB.
#[cfg(feature = "gzip")]
fn gunzip(data: &[u8]) -> Result<Vec<u8>, FontError> {
    // Ten bytes of header, then what its flags say: extra data, a name, a comment (each
    // to a zero byte), a check of the header.
    let flags = *data
        .get(3)
        .ok_or_else(|| FontError("a gzip file cut short".into()))?;
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + data
            .get(at..at + 2)
            .map_or(0, |l| u16::from_le_bytes([l[0], l[1]]) as usize);
    }
    for flag in [8, 16] {
        if flags & flag != 0 {
            at += data
                .get(at..)
                .and_then(|d| d.iter().position(|b| *b == 0))
                .map_or(data.len(), |n| n + 1);
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let packed = data
        .get(at..)
        .ok_or_else(|| FontError("a gzip file cut short".into()))?;
    miniz_oxide::inflate::decompress_to_vec_with_limit(packed, 16 << 20)
        .map_err(|e| FontError(format!("it could not be unpacked: {e}")))
}

#[cfg(not(feature = "gzip"))]
fn gunzip(_: &[u8]) -> Result<Vec<u8>, FontError> {
    bad("it is packed with gzip: unpack it first, or build Tusche with the feature `gzip`")
}

/// The most a letter may measure, in dots: a guard against files that are not fonts.
const MOST: usize = 1024;

impl Face {
    fn new(ascent: i32, descent: i32) -> Face {
        Face {
            ascent,
            descent,
            glyphs: Vec::new(),
            bits: Vec::new(),
            missing: None,
            cover: Vec::new(),
            kerns: Vec::new(),
        }
    }

    /// A letter and its rows (each `w.div_ceil(8)` bytes).
    fn add(&mut self, ch: char, mut g: Glyph, rows: &[u8]) {
        g.at = self.bits.len();
        self.bits.extend_from_slice(rows);
        self.glyphs.push((ch, g));
    }

    fn finish(mut self) -> Result<Face, FontError> {
        if self.glyphs.is_empty() {
            return bad("it has no letters");
        }
        // The first of a character wins.
        self.glyphs.sort_by_key(|g| g.0);
        self.glyphs.dedup_by_key(|g| g.0);
        self.missing = ['\u{fffd}', '?'].iter().find_map(|c| self.find(*c));
        Ok(self)
    }

    fn find(&self, ch: char) -> Option<Glyph> {
        self.glyphs
            .binary_search_by_key(&ch, |g| g.0)
            .ok()
            .map(|i| self.glyphs[i].1)
    }

    /// Dots above the line and below it, and from one line to the next.
    pub fn ascent(&self) -> i32 {
        self.ascent
    }

    pub fn descent(&self) -> i32 {
        self.descent
    }

    pub fn line_height(&self) -> i32 {
        self.ascent + self.descent
    }

    /// How many characters the face has.
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    pub fn has(&self, ch: char) -> bool {
        self.find(ch).is_some()
    }

    /// A character's letter: its own, or the face's mark for one it does not have (its
    /// replacement character, else its question mark), or none.
    pub fn glyph(&self, ch: char) -> Option<Glyph> {
        self.find(ch).or(self.missing)
    }

    /// Row `y` of a glyph's bitmap: whole bytes, the left dot in the highest bit.
    pub fn row(&self, g: &Glyph, y: usize) -> &[u8] {
        let n = g.w.div_ceil(8);
        &self.bits[g.at + y * n..g.at + (y + 1) * n]
    }

    /// Whether the face has, for each dot of its letters, how much of it the outline
    /// covers: a face cut from outlines has, and can be drawn in greys
    /// ([`Canvas::print_smooth`](crate::Canvas::print_smooth)).
    pub fn is_smooth(&self) -> bool {
        !self.cover.is_empty()
    }

    /// Row `y` of how much of each dot of a glyph is covered (0 to 255), if the face
    /// has it.
    pub fn cover(&self, g: &Glyph, y: usize) -> Option<&[u8]> {
        g.soft
            .map(|at| &self.cover[at + y * g.w..at + (y + 1) * g.w])
    }

    /// How many dots nearer (less than nothing) or further `b` stands after `a` than
    /// their advances say: the font's kerning, where it has a table of pairs.
    pub fn kerning(&self, a: char, b: char) -> i32 {
        self.kerns
            .binary_search_by_key(&(a, b), |k| k.0)
            .map_or(0, |i| self.kerns[i].1)
    }

    /// The kerning of every letter of `s` with the one before it, in all.
    fn kerned(&self, s: &str) -> i32 {
        if self.kerns.is_empty() {
            return 0;
        }
        s.chars()
            .zip(s.chars().skip(1))
            .map(|(a, b)| self.kerning(a, b))
            .sum()
    }

    /// How wide a line of text is, each dot of the face `scale` panel dots.
    pub fn width(&self, s: &str, scale: i32) -> i32 {
        (s.chars()
            .filter_map(|c| self.glyph(c))
            .map(|g| g.advance)
            .sum::<i32>()
            + self.kerned(s))
            * scale
    }

    /// How wide a line of text with smooth edges is
    /// ([`Canvas::print_smooth`](crate::Canvas::print_smooth)).
    pub fn width_smooth(&self, s: &str) -> i32 {
        s.chars()
            .filter_map(|c| self.glyph(c))
            .map(|g| g.smooth_advance)
            .sum::<i32>()
            + self.kerned(s)
    }

    /// A font in the Glyph Bitmap Distribution Format.
    pub fn from_bdf(text: &str) -> Result<Face, FontError> {
        fn nums<const N: usize>(rest: &str, what: &str) -> Result<[i32; N], FontError> {
            let v: Vec<i32> = rest
                .split_whitespace()
                .filter_map(|t| t.parse().ok())
                .collect();
            v.get(..N)
                .and_then(|v| v.try_into().ok())
                .ok_or_else(|| FontError(format!("a bad {what} line")))
        }
        if !text.trim_start().starts_with("STARTFONT") {
            return bad("not a BDF font");
        }
        let mut lines = text.lines().map(str::trim);
        let (mut bbox, mut ascent, mut descent) = ([0i32; 4], None, None);
        let mut face = Face::new(0, 0);
        while let Some(line) = lines.next() {
            let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            match key {
                "FONTBOUNDINGBOX" => bbox = nums(rest, key)?,
                "FONT_ASCENT" => ascent = Some(nums::<1>(rest, key)?[0]),
                "FONT_DESCENT" => descent = Some(nums::<1>(rest, key)?[0]),
                "STARTCHAR" => {
                    let (mut code, mut advance, mut bbx) = (None, None, bbox);
                    for line in lines.by_ref() {
                        let (key, rest) =
                            line.split_once(char::is_whitespace).unwrap_or((line, ""));
                        match key {
                            "ENCODING" => code = Some(nums::<1>(rest, key)?[0]),
                            "DWIDTH" => advance = Some(nums::<1>(rest, key)?[0]),
                            "BBX" => bbx = nums(rest, key)?,
                            "BITMAP" => break,
                            "ENDCHAR" => return bad("a letter without a bitmap"),
                            _ => {}
                        }
                    }
                    let [w, h, x, y] = bbx;
                    if w < 0 || h < 0 || w as usize > MOST || h as usize > MOST {
                        return bad("a letter of an impossible size");
                    }
                    let n = (w as usize).div_ceil(8);
                    let mut rows = Vec::with_capacity(n * h as usize);
                    for _ in 0..h {
                        let hex = lines
                            .next()
                            .ok_or_else(|| FontError("it ends in a bitmap".into()))?;
                        let mut row: Vec<u8> = (0..hex.len() / 2)
                            .filter_map(|k| u8::from_str_radix(hex.get(2 * k..2 * k + 2)?, 16).ok())
                            .collect();
                        if row.len() < hex.len() / 2 {
                            return bad("a bitmap that is not hexadecimal");
                        }
                        row.resize(n, 0);
                        rows.extend(row);
                    }
                    // A letter without a character (ENCODING -1) cannot be asked for.
                    if let Some(ch) = code
                        .and_then(|c| u32::try_from(c).ok())
                        .and_then(char::from_u32)
                    {
                        let g = Glyph {
                            w: w as usize,
                            h: h as usize,
                            left: x,
                            top: y + h,
                            advance: advance.unwrap_or(w + x),
                            at: 0,
                            soft: None,
                            smooth_advance: advance.unwrap_or(w + x),
                        };
                        face.add(ch, g, &rows);
                    }
                }
                _ => {}
            }
        }
        // Without the properties, the box around every letter says how high the font is.
        face.ascent = ascent.unwrap_or(bbox[1] + bbox[3]);
        face.descent = descent.unwrap_or(-bbox[3]);
        face.finish()
    }

    /// A PC Screen Font, version 1 or 2. Every letter is as wide as the font. With the
    /// feature `gzip`, a font packed with gzip (as `.psf.gz` and `.psfu.gz` files are) is
    /// unpacked first.
    pub fn from_psf(data: &[u8]) -> Result<Face, FontError> {
        if data.starts_with(&[0x1f, 0x8b]) {
            return Face::from_psf(&gunzip(data)?);
        }
        let le32 = |at: usize| {
            data.get(at..at + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
        };
        // Where the bitmaps start, how many, bytes each, height and width, and whether a
        // table of characters follows them.
        let (start, count, size, h, w, table, two) =
            if data.starts_with(&[0x36, 0x04]) && data.len() >= 4 {
                let (mode, h) = (data[2], data[3] as usize);
                (
                    4,
                    if mode & 1 != 0 { 512 } else { 256 },
                    h,
                    h,
                    8,
                    mode & 6 != 0,
                    false,
                )
            } else if data.starts_with(&[0x72, 0xb5, 0x4a, 0x86]) && data.len() >= 32 {
                let f = |k: usize| le32(4 + 4 * k).unwrap_or(0);
                (f(1), f(3), f(4), f(5), f(6), f(2) & 1 != 0, true)
            } else {
                return bad("not a PSF font");
            };
        let n = w.div_ceil(8);
        if w == 0
            || h == 0
            || w > MOST
            || h > MOST
            || size < n * h
            || count == 0
            || count > 0x11_0000
        {
            return bad("a letter of an impossible size");
        }
        let end = start
            .checked_add(count.saturating_mul(size))
            .filter(|e| *e <= data.len());
        let Some(end) = end else {
            return bad("it is shorter than it says");
        };
        // Which characters each bitmap is: its own number, or what the table says.
        let mut chars: Vec<Vec<char>> = vec![Vec::new(); count];
        if !table {
            chars
                .iter_mut()
                .enumerate()
                .for_each(|(i, c)| c.extend(char::from_u32(i as u32)));
        } else if two {
            // For each bitmap: characters in UTF-8, then (after 0xFE) sequences, to 0xFF.
            for (entry, c) in data[end..].split(|b| *b == 0xff).zip(chars.iter_mut()) {
                let single = entry.split(|b| *b == 0xfe).next().unwrap_or(&[]);
                c.extend(String::from_utf8_lossy(single).chars().filter(|ch| {
                    *ch != '\u{fffd}' || single.windows(3).any(|w| w == [0xef, 0xbf, 0xbd])
                }));
            }
        } else {
            // The same in 16 bits: characters, then (after 0xFFFE) sequences, to 0xFFFF.
            let mut i = 0;
            let mut seq = false;
            for pair in data[end..].chunks_exact(2) {
                match u16::from_le_bytes([pair[0], pair[1]]) {
                    0xffff => {
                        i += 1;
                        seq = false;
                        if i == count {
                            break;
                        }
                    }
                    0xfffe => seq = true,
                    v if !seq => chars[i].extend(char::from_u32(v as u32)),
                    _ => {}
                }
            }
        }
        // The line is taken to be a fifth of the height from the bottom.
        let descent = (h as i32 + 2) / 5;
        let mut face = Face::new(h as i32 - descent, descent);
        for (i, chars) in chars.iter().enumerate() {
            let at = start + i * size;
            let g = Glyph {
                w,
                h,
                left: 0,
                top: face.ascent,
                advance: w as i32,
                at: 0,
                soft: None,
                smooth_advance: w as i32,
            };
            for (k, ch) in chars.iter().enumerate() {
                if k == 0 {
                    face.add(*ch, g, &data[at..at + n * h]);
                } else {
                    // Another character of the same bitmap.
                    let first = face.glyphs[face.glyphs.len() - 1].1;
                    face.glyphs.push((*ch, first));
                }
            }
        }
        face.finish()
    }

    /// A TrueType or OpenType font at `px` dots to the em, with the characters of
    /// `ranges` (see [`LATIN`]). The letters are fitted to the dots first (hinted), by
    /// the font's own instructions or, where it has none, from its shapes: stems are
    /// whole dots wide and stand on whole dots, so text is crisp in black and white.
    /// Then a dot is ink where the outline covers half of it or
    /// more; a thin stroke, which that alone would break up or lose, is one dot wide all
    /// along, and a speck smaller than a dot (the dot of an i) is one dot.
    #[cfg(feature = "truetype")]
    pub fn from_ttf(
        data: &[u8],
        px: f32,
        ranges: &[core::ops::RangeInclusive<char>],
    ) -> Result<Face, FontError> {
        Face::from_ttf_cut(data, px, ranges, 128)
    }

    /// As [`from_ttf`](Self::from_ttf), with the coverage (1 to 255) from which a dot is
    /// ink: lower makes the letters heavier. (Thin strokes hold at any.)
    #[cfg(feature = "truetype")]
    pub fn from_ttf_cut(
        data: &[u8],
        px: f32,
        ranges: &[core::ops::RangeInclusive<char>],
        cut: u8,
    ) -> Result<Face, FontError> {
        Face::from_ttf_with(data, px, ranges, cut, true)
    }

    /// As [`from_ttf`](Self::from_ttf), without fitting the letters to the dots: their
    /// shapes are the font's own, at the cost of stems of uneven weight and soft edges.
    #[cfg(feature = "truetype")]
    pub fn from_ttf_unfitted(
        data: &[u8],
        px: f32,
        ranges: &[core::ops::RangeInclusive<char>],
    ) -> Result<Face, FontError> {
        Face::from_ttf_with(data, px, ranges, 128, false)
    }

    #[cfg(feature = "truetype")]
    fn from_ttf_with(
        data: &[u8],
        px: f32,
        ranges: &[core::ops::RangeInclusive<char>],
        cut: u8,
        fit: bool,
    ) -> Result<Face, FontError> {
        use skrifa::instance::{LocationRef, Size};
        use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, Target};
        use skrifa::{FontRef, MetadataProvider};

        if !(px.is_finite() && (2.0..=MOST as f32).contains(&px)) {
            return bad("a size that cannot be");
        }
        let font = FontRef::new(data)
            .or_else(|_| FontRef::from_index(data, 0))
            .map_err(|e| FontError(e.to_string()))?;
        let (size, place) = (Size::new(px), LocationRef::default());
        let outlines = font.outline_glyphs();
        let charmap = font.charmap();
        // Two ways of fitting the letters to the dots, for black and white: by the font's
        // own instructions, and worked out from its shapes. Many fonts carry instructions
        // that do little without smoothing, so the way that puts more of the letters'
        // straight edges on the dots is taken; the font's own, when they are close.
        let fitted = if fit {
            let way = |engine: Engine| {
                let f = HintingInstance::new(
                    &outlines,
                    size,
                    place,
                    HintingOptions {
                        engine,
                        target: Target::Mono,
                    },
                )
                .ok()?;
                let (mut on, mut all) = (0.0f32, 0.0f32);
                for id in "HEFILTNMUhnmulidbpqtr1470"
                    .chars()
                    .filter_map(|c| charmap.map(c))
                {
                    let mut o = Outline::default();
                    if outlines
                        .get(id)
                        .is_some_and(|g| g.draw(DrawSettings::hinted(&f, false), &mut o).is_ok())
                    {
                        let (a, b) = o.on_the_dots();
                        on += a;
                        all += b;
                    }
                }
                let score = if all > 0.0 { on / all } else { 0.0 };
                Some((f, score))
            };
            match (way(Engine::AutoFallback), way(Engine::Auto(None))) {
                (Some(own), Some(shapes)) if shapes.1 > own.1 + 0.1 => Some(shapes.0),
                (own, shapes) => own.or(shapes).map(|w| w.0),
            }
        } else {
            None
        };
        let metrics = font.metrics(size, place);
        let widths = font.glyph_metrics(size, place);
        let mut face = Face::new(
            metrics.ascent.round() as i32,
            (-metrics.descent).round() as i32,
        );
        // Which characters each glyph that is taken stands for.
        let mut letters: Vec<(u32, char)> = Vec::new();
        for ch in ranges.iter().flat_map(|r| r.clone()) {
            let Some(id) = charmap.map(ch) else { continue };
            letters.push((id.to_u32(), ch));
            let Some(glyph) = outlines.get(id) else {
                continue;
            };
            // The letter as the font draws it (for greys), and fitted (for dots).
            let mut plain = Outline::default();
            if glyph
                .draw(DrawSettings::unhinted(size, place), &mut plain)
                .is_err()
            {
                continue;
            }
            let mut snug = Outline::default();
            let moved = fitted
                .as_ref()
                .and_then(|f| glyph.draw(DrawSettings::hinted(f, false), &mut snug).ok());
            let advance = match &moved {
                Some(m) => m.advance_width,
                None => {
                    snug = plain.clone();
                    None
                }
            };
            // How far the pen moves on: for the fitted letter, and for the letter as drawn.
            let drawn_advance = widths.advance_width(id).unwrap_or(0.0).round() as i32;
            let advance = advance.map_or(drawn_advance, |a| a.round() as i32);
            // The dots both lie in, from the pen and the line.
            let Some((x0, y0, x1, y1)) = snug.bounds(plain.bounds(None)) else {
                let g = Glyph {
                    w: 0,
                    h: 0,
                    left: 0,
                    top: 0,
                    advance,
                    at: 0,
                    soft: Some(face.cover.len()),
                    smooth_advance: drawn_advance,
                };
                face.add(ch, g, &[]);
                continue;
            };
            let (left, top) = (x0.floor(), y1.ceil());
            let (w, h) = ((x1.ceil() - left) as usize, (top - y0.floor()) as usize);
            if w == 0 || h == 0 || w > MOST || h > MOST {
                continue;
            }
            // The dots an outline covers by `cut` or more; then, drawn finer, its thin
            // strokes kept (see `cut_fine`).
            let cut_to_dots = |o: &Outline| {
                let covered: Vec<bool> = o
                    .cover(1, left, top, w, h)
                    .iter()
                    .map(|c| *c >= cut.max(1))
                    .collect();
                let ink: Vec<bool> = o
                    .cover(FINE, left, top, w, h)
                    .iter()
                    .map(|c| *c >= 128)
                    .collect();
                cut_fine(&ink, w * FINE, h * FINE, &covered)
            };
            let mut dots = cut_to_dots(&snug);
            // The top of its dots above the line, and how many rows of them.
            let (mut rise, mut tall) = (top as i32, h);
            if moved.is_some() {
                // Fitting can close what the letter keeps apart at this size. Where the
                // dot of an i or an accent has come down onto the letter, it is lifted a
                // row; where that does not part them, or an eye has closed (an e), the
                // letter is as drawn.
                let drawn = cut_to_dots(&plain);
                let (ink, paper) = (parts(&drawn, w, true), parts(&drawn, w, false));
                if parts(&dots, w, true) < ink {
                    let lifted = (1..h).find_map(|row| {
                        let mut d = dots[..row * w].to_vec();
                        d.resize((row + 1) * w, false);
                        d.extend_from_slice(&dots[row * w..]);
                        (parts(&d, w, true) == ink).then_some(d)
                    });
                    if let Some(d) = lifted {
                        (dots, rise, tall) = (d, rise + 1, h + 1);
                    }
                }
                if parts(&dots, w, true) < ink || parts(&dots, w, false) < paper {
                    (dots, rise, tall) = (drawn, top as i32, h);
                }
            }
            let n = w.div_ceil(8);
            let mut rows = vec![0u8; n * tall];
            for (i, _) in dots.iter().enumerate().filter(|(_, d)| **d) {
                rows[i / w * n + i % w / 8] |= 0x80 >> (i % w % 8);
            }
            let g = Glyph {
                w,
                h: tall,
                left: left as i32,
                top: rise,
                advance,
                at: 0,
                soft: Some(face.cover.len()),
                smooth_advance: drawn_advance,
            };
            face.cover
                .extend_from_slice(&plain.cover(1, left, rise as f32, w, tall));
            face.add(ch, g, &rows);
        }
        // The font's table of pairs, if it has one (its `kern` table; kerning that is
        // only in the font's layout tables is not read), in dots at this size.
        letters.sort_unstable();
        let of = |id: u32| {
            let from = letters.partition_point(|l| l.0 < id);
            letters[from..]
                .iter()
                .take_while(move |l| l.0 == id)
                .map(|l| l.1)
        };
        let scale = px / metrics.units_per_em.max(1) as f32;
        if let Ok(kern) = skrifa::raw::TableProvider::kern(&font) {
            for sub in kern
                .subtables()
                .flatten()
                .filter(|s| s.is_horizontal() && !s.is_cross_stream() && !s.is_variable())
            {
                let Ok(skrifa::raw::tables::kern::SubtableKind::Format0(pairs)) = sub.kind() else {
                    continue;
                };
                for pair in pairs.pairs() {
                    let by = (pair.value() as f32 * scale).round() as i32;
                    if by != 0 {
                        for a in of(pair.left().to_u32()) {
                            face.kerns
                                .extend(of(pair.right().to_u32()).map(|b| ((a, b), by)));
                        }
                    }
                }
            }
        }
        face.kerns.sort_unstable_by_key(|k| k.0);
        face.kerns.dedup_by_key(|k| k.0);
        face.finish()
    }
}

/// A letter's outline, in dots from the pen and up from the line.
#[cfg(feature = "truetype")]
#[derive(Clone, Default)]
struct Outline {
    /// Each piece: its end, and the points that bend it on the way (none, one or two).
    pieces: Vec<(Piece, [(f32, f32); 3])>,
}

#[cfg(feature = "truetype")]
#[derive(Clone, Copy, PartialEq)]
enum Piece {
    Move,
    Line,
    Quad,
    Cubic,
}

#[cfg(feature = "truetype")]
impl skrifa::outline::OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pieces.push((Piece::Move, [(x, y); 3]));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pieces.push((Piece::Line, [(x, y); 3]));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.pieces.push((Piece::Quad, [(cx, cy), (x, y), (x, y)]));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.pieces
            .push((Piece::Cubic, [(cx0, cy0), (cx1, cy1), (x, y)]));
    }
    fn close(&mut self) {}
}

#[cfg(feature = "truetype")]
impl Outline {
    /// Around all its points and `with`: left, bottom, right, top.
    fn bounds(&self, with: Option<(f32, f32, f32, f32)>) -> Option<(f32, f32, f32, f32)> {
        self.pieces
            .iter()
            .filter(|p| p.0 != Piece::Move || self.pieces.len() > 1)
            .flat_map(|p| p.1)
            .fold(with, |b, (x, y)| {
                Some(b.map_or((x, y, x, y), |(x0, y0, x1, y1)| {
                    (x0.min(x), y0.min(y), x1.max(x), y1.max(y))
                }))
            })
    }

    /// Of its straight edges that go up or across, how much lies on the lines between
    /// dots, and how much there is: how well it is fitted to the dots.
    fn on_the_dots(&self) -> (f32, f32) {
        let (mut on, mut all, mut pen) = (0.0, 0.0, (0.0f32, 0.0f32));
        for (piece, p) in &self.pieces {
            let to = p[2];
            if *piece == Piece::Line {
                let (dx, dy) = ((to.0 - pen.0).abs(), (to.1 - pen.1).abs());
                // Its place across, if it goes up; up, if it goes across.
                let at = if dx < 0.02 && dy > 0.5 {
                    Some((to.0, dy))
                } else if dy < 0.02 && dx > 0.5 {
                    Some((to.1, dx))
                } else {
                    None
                };
                if let Some((at, long)) = at {
                    all += long;
                    if (at - at.round()).abs() < 0.06 {
                        on += long;
                    }
                }
            }
            pen = to;
        }
        (on, all)
    }

    /// How much of each dot it covers (0 to 255), for `w` by `h` dots from `left` and
    /// down from `top`, each dot cut into `fine` by `fine`.
    fn cover(&self, fine: usize, left: f32, top: f32, w: usize, h: usize) -> Vec<u8> {
        use ab_glyph_rasterizer::{point, Rasterizer};
        let k = fine as f32;
        let at = |(x, y): (f32, f32)| point((x - left) * k, (top - y) * k);
        let mut r = Rasterizer::new(w * fine, h * fine);
        let (mut start, mut pen) = ((0.0, 0.0), (0.0, 0.0));
        for (piece, p) in &self.pieces {
            match piece {
                Piece::Move => {
                    // A shape left open is closed.
                    if pen != start {
                        r.draw_line(at(pen), at(start));
                    }
                    start = p[2];
                }
                Piece::Line => r.draw_line(at(pen), at(p[2])),
                Piece::Quad => r.draw_quad(at(pen), at(p[0]), at(p[2])),
                Piece::Cubic => r.draw_cubic(at(pen), at(p[0]), at(p[1]), at(p[2])),
            }
            pen = p[2];
        }
        if pen != start {
            r.draw_line(at(pen), at(start));
        }
        let mut out = vec![0u8; w * fine * h * fine];
        r.for_each_pixel(|i, a| out[i] = (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        out
    }
}

/// How many pieces a letter's ink is in (dots that touch, at a side or a corner, are one
/// piece), or its paper (the outside and each eye; dots that touch at a side).
#[cfg(any(test, feature = "truetype"))]
fn parts(dots: &[bool], w: usize, ink: bool) -> usize {
    // With a rim of paper round it, so that the outside is one piece.
    let (pw, ph) = (w + 2, dots.len() / w.max(1) + 2);
    let mut grid = vec![!ink; pw * ph];
    for (i, d) in dots.iter().enumerate() {
        grid[(i / w + 1) * pw + i % w + 1] = *d == ink;
    }
    let (mut count, mut stack) = (0, Vec::new());
    for start in 0..grid.len() {
        if !grid[start] {
            continue;
        }
        count += 1;
        grid[start] = false;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = ((i % pw) as isize, (i / pw) as isize);
            for (dx, dy) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x + dx, y + dy);
                if (dx != 0 && dy != 0 && !ink)
                    || nx < 0
                    || ny < 0
                    || nx >= pw as isize
                    || ny >= ph as isize
                {
                    continue;
                }
                let j = ny as usize * pw + nx as usize;
                if core::mem::take(&mut grid[j]) {
                    stack.push(j);
                }
            }
        }
    }
    count
}

/// A TrueType outline is drawn this many times finer than the panel's dots before it is
/// cut to them.
#[cfg(any(test, feature = "truetype"))]
const FINE: usize = 4;

/// Which dots of a letter are ink, from the dots it covers by half (`covered`) and the
/// letter drawn [`FINE`] times finer than the panel's dots (`fw` by `fh`, whole dots).
///
/// Cutting at half coverage alone loses strokes thinner than a dot: one that lies across
/// two columns covers neither by half, and a thin font comes out as scattered specks. So:
///
/// - a dot the letter covers by half is ink, as ever;
/// - and what of the letter is thin (where a square a dot and a half wide does not fit
///   in it) is also ink in the dot that holds the most of it, across the stroke: a thin
///   stroke is at least one dot wide, and never broken along its length;
/// - a speck smaller than a dot, with nothing near it (the dot of an i), is one dot.
///
/// The tip of a stroke and the rim of a round shape are thin too, but go through
/// nowhere: they are left to their coverage, so a font of thick strokes comes out as its
/// coverage alone has it.
#[cfg(any(test, feature = "truetype"))]
fn cut_fine(ink: &[bool], fw: usize, fh: usize, covered: &[bool]) -> Vec<bool> {
    const SIDE: usize = FINE * 3 / 2;
    // Where the square fits (its top left corner), then all that such squares cover.
    let pass = |from: &[bool], all: bool, across: bool| -> Vec<bool> {
        let mut to = vec![false; fw * fh];
        for y in 0..fh {
            for x in 0..fw {
                let at = |k: usize| {
                    // Shrinking looks ahead, growing back; outside the letter is nothing.
                    let (x, y) = match (across, all) {
                        (true, true) => (x + k, y),
                        (true, false) => (x.wrapping_sub(k), y),
                        (false, true) => (x, y + k),
                        (false, false) => (x, y.wrapping_sub(k)),
                    };
                    x < fw && y < fh && from[y * fw + x]
                };
                to[y * fw + x] = if all {
                    (0..SIDE).all(at)
                } else {
                    (0..SIDE).any(at)
                };
            }
        }
        to
    };
    let fits = pass(&pass(ink, true, true), true, false);
    let thick = pass(&pass(&fits, false, true), false, false);

    // Which way a thin stroke goes: through each fine dot of it, how far what is thin
    // runs across and how far down. A stroke that goes down is long down and short across.
    let ink: Vec<bool> = ink.iter().zip(&thick).map(|(i, t)| *i && !*t).collect();
    let (mut across, mut down) = (vec![0u32; fw * fh], vec![0u32; fw * fh]);
    for y in 0..fh {
        for x in 0..fw {
            if ink[y * fw + x] {
                across[y * fw + x] = 1 + if x > 0 { across[y * fw + x - 1] } else { 0 };
                down[y * fw + x] = 1 + if y > 0 { down[(y - 1) * fw + x] } else { 0 };
            }
        }
    }
    for y in (0..fh).rev() {
        for x in (0..fw).rev() {
            if x + 1 < fw && ink[y * fw + x] && ink[y * fw + x + 1] {
                across[y * fw + x] = across[y * fw + x + 1];
            }
            if y + 1 < fh && ink[y * fw + x] && ink[(y + 1) * fw + x] {
                down[y * fw + x] = down[(y + 1) * fw + x];
            }
        }
    }

    let (w, h) = (fw / FINE, fh / FINE);
    // For each dot: how much of it is thick, how much thin, and whether the thin in it
    // is of a stroke that goes down (to be thinned across).
    let (mut much, mut thin, mut leans) = (vec![0u32; w * h], vec![0u32; w * h], vec![0i32; w * h]);
    // Which of a dot's fine columns and rows have thin in them.
    let (mut cols, mut rows) = (vec![0u32; w * h], vec![0u32; w * h]);
    for y in 0..h {
        for x in 0..w {
            let mut lean = 0i32;
            for j in 0..FINE {
                for i in 0..FINE {
                    let at = (y * FINE + j) * fw + x * FINE + i;
                    if thick[at] {
                        much[y * w + x] += 1;
                    }
                    if ink[at] {
                        thin[y * w + x] += 1;
                        lean += (down[at] >= across[at]) as i32 * 2 - 1;
                        cols[y * w + x] |= 1 << i;
                        rows[y * w + x] |= 1 << j;
                    }
                }
            }
            leans[y * w + x] = lean;
        }
    }
    // Dot `dx, dy` from dot `i`: the thin in it, whether coverage has it, and which of
    // its fine columns and rows have thin in them.
    let at = |i: usize, dx: isize, dy: isize| {
        let (x, y) = (
            (i % w).wrapping_add_signed(dx),
            (i / w).wrapping_add_signed(dy),
        );
        if x < w && y < h {
            let j = y * w + x;
            (thin[j], covered[j], cols[j], rows[j])
        } else {
            (0, false, 0, 0)
        }
    };
    let full = (1u32 << FINE) - 1;
    // Whether dot `i` is where a stroke going `down` (or across) is to be ink.
    let most = |i: usize, down: bool| {
        let (before, after) = if down {
            (at(i, -1, 0), at(i, 1, 0))
        } else {
            (at(i, 0, -1), at(i, 0, 1))
        };
        // The stroke goes right through here (this dot and those it lies across): not
        // the tip of a stroke, nor the rim a round shape leaves.
        let through = if down {
            rows[i] | before.3 | after.3
        } else {
            cols[i] | before.2 | after.2
        };
        // It has the most of the stroke (of two alike, the first), and coverage has not
        // put the stroke in the dot beside it already.
        through == full && thin[i] > before.0 && thin[i] >= after.0 && !before.1 && !after.1
    };
    // Whether dot `i` is where a speck (the dot of an i, a full stop) is to be ink: what
    // is thin here goes through nowhere, coverage has nothing near, and of the dots the
    // speck lies in this one has the most (of those alike, the first).
    let speck = |i: usize| {
        let around = |dx: isize, dy: isize| at(i, dx, dy);
        let across = rows[i] | around(-1, 0).3 | around(1, 0).3;
        let down = cols[i] | around(0, -1).2 | around(0, 1).2;
        across != full
            && down != full
            && (-1..=1).all(|dy| {
                (-1..=1).all(|dx| {
                    let (t, has, ..) = around(dx, dy);
                    (dx, dy) == (0, 0)
                        || (!has && (t < thin[i] || (t == thin[i] && (dy, dx) > (0, 0))))
                })
            })
    };
    (0..w * h)
        .map(|i| {
            if covered[i] {
                return true;
            }
            if thin[i] > 0 && much[i] == 0 && speck(i) {
                return true;
            }
            // Enough thin to be a stroke, and not the sliver a round thick shape leaves.
            if thin[i] < 2 || thin[i] * 2 < much[i] {
                return false;
            }
            most(i, leans[i] >= 0)
        })
        .collect()
}

/// The characters of western European languages: ASCII, Latin-1, and the quotes, dashes,
/// bullet and ellipsis of typeset text.
pub const LATIN: [core::ops::RangeInclusive<char>; 3] =
    [' '..='~', '\u{a0}'..='\u{ff}', '\u{2010}'..='\u{2026}'];

impl crate::Canvas {
    /// One line of text in a face, its top left corner at (x, y) (the line is the
    /// face's ascent below), each dot of the face `scale` panel dots square.
    pub fn print(&mut self, face: &Face, s: &str, x: i32, y: i32, scale: i32, ink: crate::Ink) {
        let (mut pen, line) = (x, y + face.ascent() * scale);
        let mut before = None;
        for ch in s.chars() {
            let Some(g) = face.glyph(ch) else { continue };
            pen += before.replace(ch).map_or(0, |b| face.kerning(b, ch)) * scale;
            for row in 0..g.h {
                let bits = face.row(&g, row);
                let on = |col: usize| bits[col / 8] & (0x80 >> (col % 8)) != 0;
                // Runs of dots as one rectangle each.
                let mut col = 0;
                while col < g.w {
                    if !on(col) {
                        col += 1;
                        continue;
                    }
                    let start = col;
                    while col < g.w && on(col) {
                        col += 1;
                    }
                    let r = crate::Rect::new(
                        pen + (g.left + start as i32) * scale,
                        line + (row as i32 - g.top) * scale,
                        ((col - start) as i32 * scale) as u32,
                        scale as u32,
                    );
                    self.rect(r, ink);
                }
            }
            pen += g.advance * scale;
        }
    }

    /// One line of text with smooth edges, in greys: `ink` on `paper` (0 black to 255
    /// white), in the panel's sixteen greys. For text that stands still and is shown in
    /// the panel's grey mode: the quick mode shows black and white only, and there
    /// [`print`](Self::print) is the one to use. A face without coverage (a bitmap font)
    /// is drawn as `print` draws it.
    ///
    /// The edges are mixed from `ink` and `paper`, not from what is on the canvas, so
    /// that drawing the same text again changes nothing.
    pub fn print_smooth(&mut self, face: &Face, s: &str, x: i32, y: i32, ink: u8, paper: u8) {
        if !face.is_smooth() {
            return self.print(face, s, x, y, 1, crate::Ink::Grey(ink));
        }
        let (mut pen, line) = (x, y + face.ascent());
        let mut before = None;
        for ch in s.chars() {
            let Some(g) = face.glyph(ch) else { continue };
            pen += before.replace(ch).map_or(0, |b| face.kerning(b, ch));
            for row in 0..g.h {
                let Some(cover) = face.cover(&g, row) else {
                    break;
                };
                // Of the panel's sixteen greys, the nearest to the mix.
                let grey = |c: u8| {
                    let v = paper as i32 + (ink as i32 - paper as i32) * c as i32 / 255;
                    ((v * 15 + 127) / 255 * 17) as u8
                };
                // Runs of dots of one grey as one span each.
                let mut col = 0;
                while col < g.w {
                    let v = grey(cover[col]);
                    let start = col;
                    while col < g.w && grey(cover[col]) == v {
                        col += 1;
                    }
                    if cover[start] != 0 {
                        let x0 = pen + g.left + start as i32;
                        self.span(
                            line + row as i32 - g.top,
                            x0,
                            x0 + (col - start) as i32,
                            crate::Ink::Grey(v),
                        );
                    }
                }
            }
            pen += g.smooth_advance;
        }
    }

    /// A line of text in a face in the middle of `r`.
    pub fn print_mid(&mut self, face: &Face, s: &str, r: crate::Rect, scale: i32, ink: crate::Ink) {
        let x = r.x + (r.w as i32 - face.width(s, scale)) / 2;
        let y = r.y + (r.h as i32 - face.line_height() * scale) / 2;
        self.print(face, s, x, y, scale, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Canvas, Font, Ink, Style};

    const BDF: &str = "STARTFONT 2.1
FONT -test-tiny
SIZE 8 75 75
FONTBOUNDINGBOX 6 8 0 -2
STARTPROPERTIES 2
FONT_ASCENT 6
FONT_DESCENT 2
ENDPROPERTIES
CHARS 4
STARTCHAR L
ENCODING 76
SWIDTH 500 0
DWIDTH 5 0
BBX 4 6 0 0
BITMAP
80
80
80
80
80
F0
ENDCHAR
STARTCHAR comma
ENCODING 44
DWIDTH 3 0
BBX 2 3 0 -2
BITMAP
40
40
80
ENDCHAR
STARTCHAR question
ENCODING 63
DWIDTH 4 0
BBX 3 6 0 0
BITMAP
E0
20
40
40
00
40
ENDCHAR
STARTCHAR wide
ENCODING 9472
DWIDTH 10 0
BBX 10 1 0 2
BITMAP
FFC0
ENDCHAR
ENDFONT
";

    fn dots(c: &Canvas) -> Vec<(usize, usize)> {
        (0..c.height())
            .flat_map(|y| (0..c.width()).map(move |x| (x, y)))
            .filter(|(x, y)| c.pixels()[y * c.width() + x] == 0)
            .collect()
    }

    fn paper(w: usize, h: usize) -> Canvas {
        let mut c = Canvas::new(w, h);
        c.fill(Ink::White);
        c
    }

    #[test]
    fn a_bdf_font_keeps_each_letters_size_and_place() {
        let f = Face::from_bdf(BDF).unwrap();
        assert_eq!(
            (f.len(), f.ascent(), f.descent(), f.line_height()),
            (4, 6, 2, 8)
        );
        assert_eq!(f.width("L,L", 1), 13);
        assert_eq!(f.width("L─", 2), 30);
        let mut c = paper(24, 10);
        c.print(&f, "L,", 1, 1, 1, Ink::Black);
        // The L stands on the line (six below the top); the comma hangs two under it.
        let want = vec![
            (1, 1),
            (1, 2),
            (1, 3),
            (1, 4),
            (1, 5),
            (1, 6),
            (2, 6),
            (3, 6),
            (4, 6),
            (7, 6),
            (7, 7),
            (6, 8),
        ];
        let mut got = dots(&c);
        got.sort_by_key(|p| (p.0 > 4, p.1, p.0));
        assert_eq!(got, want);
        // A letter the font does not have is its question mark; one over a byte wide is whole.
        assert_eq!(f.glyph('é'), f.glyph('?'));
        let mut c = paper(24, 10);
        c.print(&f, "─", 2, 0, 1, Ink::Black);
        assert_eq!(dots(&c), (2..12).map(|x| (x, 3)).collect::<Vec<_>>());
        assert!(Face::from_bdf("hello").is_err());
        assert!(Face::from_bdf("STARTFONT 2.1\nENDFONT\n").is_err());
        assert!(Face::from_bdf(&BDF.replace("BBX 4 6 0 0", "BBX 4 60000 0 0")).is_err());
        assert!(
            Face::from_bdf(&BDF[..BDF.find("F0").unwrap()]).is_err(),
            "cut off in a bitmap"
        );
    }

    /// The built-in font as a PSF: version 2 with a table of characters, or version 1.
    fn psf(two: bool, table: bool) -> Vec<u8> {
        let font = Font::ink();
        let chars: Vec<char> = (' '..='~').chain("×·▶◀♥★".chars()).collect();
        let mut out: Vec<u8> = Vec::new();
        if two {
            out.extend([0x72, 0xb5, 0x4a, 0x86]);
            for v in [
                0u32,
                32,
                table as u32,
                if table { chars.len() as u32 } else { 256 },
                8,
                8,
                6,
            ] {
                out.extend(v.to_le_bytes());
            }
        } else {
            out.extend([0x36, 0x04, if table { 2 } else { 0 }, 8]);
        }
        let count = if two && table { chars.len() } else { 256 };
        for i in 0..count {
            // Without a table a bitmap's number is its character.
            let ch = if table {
                chars.get(i).copied()
            } else {
                char::from_u32(i as u32).filter(|c| (' '..='~').contains(c))
            };
            match ch {
                Some(ch) => out.extend(font.glyph(ch).iter().map(|r| r << 3)),
                None => out.extend([0u8; 8]),
            }
        }
        if table {
            for i in 0..count {
                let ch = chars.get(i).copied().unwrap_or('\u{2400}');
                if two {
                    out.extend(ch.to_string().bytes());
                    // The heart is also the letter for a second character, and for a sequence.
                    if ch == '♥' {
                        out.extend("♡".bytes());
                        out.extend([0xfe, b'<', b'3']);
                    }
                    out.push(0xff);
                } else {
                    out.extend((ch as u16).to_le_bytes());
                    out.extend(0xffffu16.to_le_bytes());
                }
            }
        }
        out
    }

    #[test]
    fn a_psf_font_draws_the_dots_of_the_built_in_font_it_was_made_from() {
        // Version 2 says how wide its letters are (six here); version 1's are always eight.
        for (two, wide) in [(true, 6), (false, 8)] {
            let f = Face::from_psf(&psf(two, true)).unwrap();
            assert_eq!((f.line_height(), f.width("ab", 3)), (8, 2 * wide * 3));
            let (mut c, mut own) = (paper(200, 12), paper(200, 12));
            c.print(&f, "Tusche 5×7 ♥", 2, 1, 1, Ink::Black);
            own.text(
                &Font::ink(),
                "Tusche 5×7 ♥",
                2,
                1,
                Style::new(1).spaced(wide - 6),
                Ink::Black,
            );
            assert!(
                c.pixels() == own.pixels(),
                "version {} with a table",
                if two { 2 } else { 1 }
            );
        }
        let f = Face::from_psf(&psf(true, true)).unwrap();
        assert_eq!(f.glyph('♡'), f.glyph('♥'));
        assert!(
            !f.has('<') || f.glyph('<') != f.glyph('♥'),
            "a sequence is not a character"
        );
        // Without a table: a bitmap's number is its character.
        for two in [true, false] {
            let f = Face::from_psf(&psf(two, false)).unwrap();
            let (mut c, mut own) = (paper(80, 12), paper(80, 12));
            c.print(&f, "Plain~", 2, 1, 1, Ink::Black);
            own.text(
                &Font::ink(),
                "Plain~",
                2,
                1,
                Style::new(1).spaced(if two { 0 } else { 2 }),
                Ink::Black,
            );
            assert!(c.pixels() == own.pixels());
            assert_eq!(f.len(), 256);
        }
        assert!(Face::from_psf(b"not a font").is_err());
        let whole = psf(true, false);
        assert!(
            Face::from_psf(&whole[..whole.len() - 9]).is_err(),
            "shorter than it says"
        );
        assert!(Face::from_psf(&[0x36, 0x04, 0, 0]).is_err());
    }

    /// A letter drawn fine from a rule for each of its fine dots, cut to dots, as rows of
    /// `#` and `.`.
    fn cut(w: usize, h: usize, ink: impl Fn(i32, i32) -> bool) -> Vec<String> {
        let (fw, fh) = (w * FINE, h * FINE);
        let fine: Vec<bool> = (0..fw * fh)
            .map(|i| ink((i % fw) as i32, (i / fw) as i32))
            .collect();
        let covered: Vec<bool> = (0..w * h)
            .map(|i| {
                (0..FINE * FINE)
                    .filter(|k| fine[(i / w * FINE + k / FINE) * fw + i % w * FINE + k % FINE])
                    .count()
                    * 2
                    >= FINE * FINE
            })
            .collect();
        let dots = cut_fine(&fine, fw, fh, &covered);
        dots.chunks(w)
            .map(|r| r.iter().map(|d| if *d { '#' } else { '.' }).collect())
            .collect()
    }

    #[test]
    fn a_thin_stroke_is_one_dot_wide_and_never_broken() {
        // Half a dot wide, right across two columns: half coverage alone has neither.
        assert_eq!(
            cut(4, 3, |x, _| (7..9).contains(&x)),
            [".#..", ".#..", ".#.."]
        );
        // The same lying down.
        assert_eq!(
            cut(3, 4, |_, y| (7..9).contains(&y)),
            ["...", "###", "...", "..."]
        );
        // A quarter of a dot wide, in one column.
        assert_eq!(cut(3, 2, |x, _| x == 5), [".#.", ".#."]);
        // Leaning: a dot in every row, each touching the next.
        for lean in [1, 2, 3] {
            let rows = cut(16, 8, |x, y| (0..2).contains(&(x - 3 - y * lean / 2)));
            let at: Vec<i32> = rows
                .iter()
                .map(|r| {
                    r.find('#')
                        .unwrap_or_else(|| panic!("a broken stroke: {rows:#?}"))
                        as i32
                })
                .collect();
            assert!(
                rows.iter().all(|r| r.matches('#').count() <= 2),
                "{rows:#?}"
            );
            assert!(at.windows(2).all(|p| (p[1] - p[0]).abs() <= 2), "{rows:#?}");
        }
        // A ring half a dot thick is closed all round.
        let ring = cut(12, 12, |x, y| {
            let d = (((x - 24) * (x - 24) + (y - 24) * (y - 24)) as f32).sqrt();
            (17.0..19.0).contains(&d)
        });
        let ink: Vec<(i32, i32)> = (0..144)
            .filter(|i| ring[i / 12].as_bytes()[i % 12] == b'#')
            .map(|i| ((i % 12) as i32, (i / 12) as i32))
            .collect();
        assert!(ink.len() >= 24, "{ring:#?}");
        for (x, y) in &ink {
            let near = ink
                .iter()
                .filter(|(a, b)| (a - x).abs() <= 1 && (b - y).abs() <= 1)
                .count();
            assert!(near >= 3, "an end at {x},{y}: {ring:#?}");
        }
    }

    #[test]
    fn a_speck_is_one_dot_and_a_tip_is_left_to_its_coverage() {
        // Half a dot square, on the corner of four dots: a quarter of it in each.
        assert_eq!(
            cut(4, 4, |x, y| (7..9).contains(&x) && (7..9).contains(&y)),
            ["....", ".#..", "....", "...."]
        );
        // In one dot, and too small to cover half of it.
        assert_eq!(
            cut(3, 3, |x, y| (5..7).contains(&x) && (5..7).contains(&y)),
            ["...", ".#.", "..."]
        );
        // A thick bar with a thin tip under it and a thin rim over it: the bar alone.
        let bar = |x: i32, y: i32| (4..28).contains(&x) && (5..12).contains(&y);
        let more = |x: i32, y: i32| {
            bar(x, y)
                || ((14..16).contains(&x) && (12..14).contains(&y))
                || ((8..24).contains(&x) && y == 4)
        };
        assert_eq!(cut(8, 4, more), cut(8, 4, bar));
        assert_eq!(
            cut(8, 4, bar),
            ["........", ".######.", ".######.", "........"]
        );
    }

    #[test]
    fn the_pieces_of_a_letter_are_counted() {
        let grid = |rows: &[&str]| {
            rows.concat()
                .bytes()
                .map(|b| b == b'#')
                .collect::<Vec<bool>>()
        };
        // An i: a dot and a stem. An o: one piece of ink, the outside and an eye.
        let i = grid(&["#", ".", "#", "#"]);
        assert_eq!((parts(&i, 1, true), parts(&i, 1, false)), (2, 1));
        let o = grid(&[".##.", "#..#", "#..#", ".##."]);
        assert_eq!((parts(&o, 4, true), parts(&o, 4, false)), (1, 2));
        // Ink joins at a corner; paper does not.
        let x = grid(&["#.", ".#"]);
        assert_eq!((parts(&x, 2, true), parts(&x, 2, false)), (1, 1));
        let b = grid(&["###", "#.#", "###", "#.#", "###"]);
        assert_eq!((parts(&b, 3, true), parts(&b, 3, false)), (1, 3));
    }

    #[test]
    fn what_is_thick_is_cut_at_half_coverage_as_before() {
        // Two dots wide, a quarter of a dot off the grid.
        assert_eq!(cut(5, 2, |x, _| (5..13).contains(&x)), [".##..", ".##.."]);
        // A disc: the dots it covers by half, with no specks around it.
        let disc = cut(10, 10, |x, y| {
            (x - 20) * (x - 20) + (y - 20) * (y - 20) <= 15 * 15
        });
        for (j, row) in disc.iter().enumerate() {
            for (i, d) in row.bytes().enumerate() {
                let covered = (0..16).filter(|k| {
                    let (x, y) = ((i * 4 + k % 4) as i32, (j * 4 + k / 4) as i32);
                    (x - 20) * (x - 20) + (y - 20) * (y - 20) <= 15 * 15
                });
                assert_eq!(d == b'#', covered.count() >= 8, "at {i},{j}: {disc:#?}");
            }
        }
    }

    #[test]
    fn kerned_pairs_stand_nearer_and_measure_less() {
        let mut f = Face::from_bdf(BDF).unwrap();
        let plain = (f.width("LL,", 2), {
            let mut c = paper(40, 12);
            c.print(&f, "LL", 1, 1, 1, Ink::Black);
            dots(&c)
        });
        f.kerns = vec![(('L', ','), 1), (('L', 'L'), -2)];
        assert_eq!((f.kerning('L', 'L'), f.kerning(',', 'L')), (-2, 0));
        assert_eq!(f.width("LL,", 2), plain.0 - 2);
        let mut c = paper(40, 12);
        c.print(&f, "LL", 1, 1, 1, Ink::Black);
        // The second L two dots nearer; the first where it was.
        let moved: Vec<(usize, usize)> = plain
            .1
            .iter()
            .map(|(x, y)| if *x > 5 { (x - 2, *y) } else { (*x, *y) })
            .collect();
        let (mut got, mut want) = (dots(&c), moved);
        got.sort_unstable();
        want.sort_unstable();
        // Where the two now lie over each other a dot is one dot.
        want.dedup();
        assert_eq!(got, want);
    }

    #[cfg(feature = "gzip")]
    #[test]
    fn a_font_packed_with_gzip_is_unpacked() {
        let plain = psf(true, true);
        // A gzip file: its header with a name in it, the font deflated, and its tail.
        let mut gz = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3];
        gz.extend(b"font.psfu\0");
        gz.extend(miniz_oxide::deflate::compress_to_vec(&plain, 6));
        gz.extend([0u8; 8]);
        assert_eq!(
            Face::from_psf(&gz).unwrap(),
            Face::from_psf(&plain).unwrap()
        );
        assert!(Face::from_psf(&gz[..40]).is_err());
    }

    #[test]
    fn a_face_is_scaled_clipped_and_centred() {
        let f = Face::from_bdf(BDF).unwrap();
        let mut c = paper(40, 30);
        c.print(&f, "L", 0, 0, 3, Ink::Black);
        assert_eq!(dots(&c).len(), 9 * 9);
        c.print(&f, "LLLLLLLLLLLL", -7, 25, 3, Ink::Black);
        let mut c = paper(40, 30);
        c.print_mid(&f, "L", crate::Rect::new(0, 0, 40, 30), 1, Ink::Black);
        assert_eq!(dots(&c)[0], (17, 11));
    }
}
