//! Fonts app catalogue: `fonts-catalogue` downloads and checks every font listed in
//! `apps/fonts/catalogue.src.toml` and writes `apps/fonts/catalogue.json`; `fonts-verify`
//! re-checks size and sha256 of every file in that JSON (URL rot check).

use base64::Engine;
use rosie_fonts::catalog::{self, Face, Family, FontFile, LicenceFile};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{Flags, Result};

const PREVIEW_W: u32 = 560;
const PREVIEW_H: u32 = 64;
const PREVIEW_PX: f32 = 34.0;

#[derive(Debug, Deserialize)]
pub struct Src {
    pub version: u64,
    #[serde(rename = "family")]
    pub families: Vec<SrcFamily>,
}

#[derive(Debug, Deserialize)]
pub struct SrcFamily {
    pub id: String,
    pub name: String,
    pub category: catalog::Category,
    #[serde(default)]
    pub scripts: Vec<String>,
    #[serde(default)]
    pub designer: String,
    #[serde(default)]
    pub description: String,
    pub licence: String,
    pub licence_url: String,
    #[serde(default)]
    pub homepage: String,
    pub files: Vec<SrcFile>,
    #[serde(default)]
    pub sample: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SrcFile {
    pub face: Face,
    pub url: String,
}

pub fn parse_src(text: &str) -> Result<Src> {
    toml::from_str(text).map_err(|e| format!("catalogue.src.toml: {e}"))
}

pub fn cache_dir(root: &Path, flags: &Flags) -> PathBuf {
    match flags.iter().find(|(k, _)| k == "cache") {
        Some((_, v)) => PathBuf::from(v),
        None => root.join("target/fonts-cache"),
    }
}

/// Installed file name: `<name>-<Suffix>.<ext lowercased>`; the extension comes from the URL.
pub fn font_file_name(name: &str, face: Face, url: &str) -> Result<String> {
    let last = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or("");
    let ext = last
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .ok_or(format!("{url}: no file extension"))?;
    Ok(format!("{name}-{}.{ext}", face.suffix()))
}

pub fn licence_file_name(name: &str) -> String {
    format!("{name}-LICENSE.txt")
}

fn sha_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent("rosie-apps-xtask")
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build()
}

/// Bytes of `url`, from `cache_file` if present, else downloaded (and cached).
fn fetch(agent: &ureq::Agent, url: &str, cache_file: &Path) -> Result<Vec<u8>> {
    if let Ok(b) = std::fs::read(cache_file) {
        if !b.is_empty() {
            return Ok(b);
        }
    }
    let mut last = String::new();
    for _ in 0..3 {
        match agent.get(url).call() {
            Ok(resp) => {
                let mut buf = Vec::new();
                use std::io::Read;
                match resp
                    .into_reader()
                    .take(catalog::MAX_FILE_SIZE + 1)
                    .read_to_end(&mut buf)
                {
                    Ok(_) if !buf.is_empty() && buf.len() as u64 <= catalog::MAX_FILE_SIZE => {
                        if let Some(d) = cache_file.parent() {
                            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                        }
                        std::fs::write(cache_file, &buf).map_err(|e| e.to_string())?;
                        return Ok(buf);
                    }
                    Ok(_) => last = "empty or too large".into(),
                    Err(e) => last = e.to_string(),
                }
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("{url}: {last}"))
}

/// Crop or pad to PREVIEW_W x PREVIEW_H white; ink keeps its left edge and is centred vertically.
pub fn fit_preview(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (ow, oh) = (PREVIEW_W as usize, PREVIEW_H as usize);
    let (w, h) = (w as usize, h as usize);
    let ink = |y: usize| src[y * w..(y + 1) * w].iter().any(|&p| p < 200);
    let top = (0..h).find(|&y| ink(y)).unwrap_or(0);
    let bot = (0..h)
        .rev()
        .find(|&y| ink(y))
        .unwrap_or(h.saturating_sub(1));
    let ink_h = (bot + 1).saturating_sub(top).max(1);
    // Destination row of the ink's first row (may be negative if the ink is taller than the box).
    let dst_top = (oh as i64 - ink_h as i64) / 2;
    let shift = dst_top - top as i64;
    let mut out = vec![255u8; ow * oh];
    for y in 0..h {
        let dy = y as i64 + shift;
        if dy < 0 || dy >= oh as i64 {
            continue;
        }
        let n = w.min(ow);
        out[dy as usize * ow..dy as usize * ow + n].copy_from_slice(&src[y * w..y * w + n]);
    }
    out
}

fn encode_png(pixels: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, PREVIEW_W, PREVIEW_H);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(pixels).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn make_preview(font: &Path, text: &str, who: &str) -> Result<(Vec<u8>, String)> {
    // Shrink until the text fits on one line (a wrapped second line would be clipped).
    let mut img = None;
    for px in [PREVIEW_PX, 30.0, 27.0, 24.0, 21.0] {
        let i = rosie_fonts::sample::render(font, text, px, PREVIEW_W, PREVIEW_H)
            .ok_or(format!("{who}: could not render the preview text"))?;
        let one_line = (i.height as f32) < px * 1.6;
        img = Some(i);
        if one_line {
            break;
        }
    }
    let img = img.ok_or(format!("{who}: could not render the preview text"))?;
    let px = fit_preview(&img.pixels, img.width, img.height);
    let png = encode_png(&px)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    Ok((px, b64))
}

/// UTC time as RFC 3339, no external crates.
fn rfc3339(secs: u64) -> String {
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn latin(f: &SrcFamily) -> bool {
    f.sample.is_none()
}

pub fn catalogue(root: &Path, cache: &Path) -> Result<()> {
    let dir = root.join("apps/fonts");
    let text = std::fs::read_to_string(dir.join("catalogue.src.toml"))
        .map_err(|e| format!("catalogue.src.toml: {e}"))?;
    let src = parse_src(&text)?;
    let ag = agent();
    let mut families = Vec::new();
    let mut rows = Vec::new();
    let mut sheet: Vec<Vec<u8>> = Vec::new();
    let (mut total, mut previews) = (0u64, 0usize);
    for sf in &src.families {
        eprintln!("{}", sf.id);
        let cdir = cache.join(&sf.id);
        let mut files = Vec::new();
        let mut regular: Option<PathBuf> = None;
        for f in &sf.files {
            let file = font_file_name(&sf.name, f.face, &f.url)?;
            let path = cdir.join(&file);
            let data = fetch(&ag, &f.url, &path)?;
            let who = format!("{} / {file}", sf.id);
            let info = rosie_fonts::fontcheck::check(&path).map_err(|e| format!("{who}: {e}"))?;
            if info.variable {
                return Err(format!(
                    "{who}: variable font; the catalogue needs static faces"
                ));
            }
            if f.face == Face::Regular {
                regular = Some(path.clone());
                if latin(sf) {
                    let face =
                        ttf_parser::Face::parse(&data, 0).map_err(|e| format!("{who}: {e}"))?;
                    let missing: String = ('a'..='z')
                        .filter(|&c| face.glyph_index(c).is_none())
                        .collect();
                    if !missing.is_empty() {
                        eprintln!("warning: {who}: regular face lacks glyphs for \"{missing}\"");
                    }
                }
            }
            files.push(FontFile {
                face: f.face,
                file,
                url: f.url.clone(),
                sha256: sha_hex(&data),
                size: data.len() as u64,
            });
        }
        let lfile = licence_file_name(&sf.name);
        let ldata = fetch(&ag, &sf.licence_url, &cdir.join(&lfile))?;
        let licence_file = LicenceFile {
            file: lfile,
            url: sf.licence_url.clone(),
            sha256: sha_hex(&ldata),
            size: ldata.len() as u64,
        };
        let regular = regular.ok_or(format!("{}: no regular face", sf.id))?;
        let text = match &sf.sample {
            Some(s) => format!("{}  {s}", sf.name),
            None => sf.name.clone(),
        };
        let (px, b64) = make_preview(&regular, &text, &sf.id)?;
        previews += b64.len();
        sheet.push(px);
        let fam = Family {
            id: sf.id.clone(),
            name: sf.name.clone(),
            category: sf.category,
            scripts: sf.scripts.clone(),
            designer: sf.designer.clone(),
            description: sf.description.clone(),
            licence: sf.licence.clone(),
            homepage: sf.homepage.clone(),
            licence_file,
            files,
            sample: sf.sample.clone(),
            preview: Some(b64),
        };
        total += fam.total_size();
        rows.push(format!(
            "{:<24} {:<10} {:>2} faces {:>10} {}",
            fam.id,
            fam.category.label(),
            fam.files.len(),
            rosie_fonts::fmt_size(fam.total_size()),
            fam.licence
        ));
        families.push(fam);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let doc = serde_json::json!({
        "format": 1,
        "version": src.version,
        "generated": rfc3339(now),
        "families": families,
    });
    let mut out = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    out.push('\n');
    let target = dir.join("catalogue.json");
    std::fs::write(&target, &out).map_err(|e| e.to_string())?;

    let back = catalog::parse(out.as_bytes()).map_err(|e| e.to_string())?;
    if !back.rejected.is_empty() || back.families.len() != families.len() {
        return Err(format!(
            "catalogue.json rejected by the app's parser:\n  {}",
            back.rejected.join("\n  ")
        ));
    }
    // Contact sheet for eyeballing: PNG named by $FONTS_SHEET if set.
    if let Ok(p) = std::env::var("FONTS_SHEET") {
        write_sheet(&sheet, Path::new(&p))?;
    }
    for r in rows {
        println!("{r}");
    }
    println!(
        "{} families, fonts total {}, previews {} KB (base64), catalogue.json {} KB",
        families.len(),
        rosie_fonts::fmt_size(total),
        previews / 1024,
        out.len() / 1024
    );
    println!("wrote {}", target.display());
    Ok(())
}

fn write_sheet(imgs: &[Vec<u8>], path: &Path) -> Result<()> {
    let (w, h) = (PREVIEW_W as usize, PREVIEW_H as usize);
    let rows = imgs.len() * (h + 1);
    let mut px = vec![128u8; w * rows];
    for (i, im) in imgs.iter().enumerate() {
        let o = i * (h + 1) * w;
        px[o..o + w * h].copy_from_slice(im);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, rows as u32);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(&px).map_err(|e| e.to_string())?;
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}

pub fn verify(root: &Path, cache: &Path) -> Result<()> {
    let bytes = std::fs::read(root.join("apps/fonts/catalogue.json"))
        .map_err(|e| format!("catalogue.json: {e}"))?;
    let cat = catalog::parse(&bytes).map_err(|e| e.to_string())?;
    if !cat.rejected.is_empty() {
        return Err(format!(
            "catalogue.json has rejected families:\n  {}",
            cat.rejected.join("\n  ")
        ));
    }
    let ag = agent();
    let (mut n, mut bad) = (0, Vec::new());
    for fam in &cat.families {
        let items = fam
            .files
            .iter()
            .map(|f| (&f.file, &f.url, &f.sha256, f.size))
            .chain(std::iter::once((
                &fam.licence_file.file,
                &fam.licence_file.url,
                &fam.licence_file.sha256,
                fam.licence_file.size,
            )));
        for (file, url, sha, size) in items {
            n += 1;
            match fetch(&ag, url, &cache.join(&fam.id).join(file)) {
                Err(e) => bad.push(format!("{}/{file}: {e}", fam.id)),
                Ok(d) if d.len() as u64 != size => {
                    bad.push(format!("{}/{file}: size {} != {size}", fam.id, d.len()))
                }
                Ok(d) if sha_hex(&d) != *sha => {
                    bad.push(format!("{}/{file}: sha256 mismatch", fam.id))
                }
                Ok(_) => {}
            }
        }
    }
    if bad.is_empty() {
        println!("ok: {n} files in {} families", cat.families.len());
        Ok(())
    } else {
        Err(format!(
            "{} of {n} files failed:\n  {}",
            bad.len(),
            bad.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn src_parses() {
        let s = parse_src(
            r#"version = 3
[[family]]
id = "x-y"
name = "X Y"
category = "serif"
licence = "OFL-1.1"
licence_url = "https://e.org/OFL.txt"
sample = "abc"
files = [ { face = "bold-italic", url = "https://e.org/XY-BoldItalic.OTF" } ]
"#,
        )
        .unwrap();
        assert_eq!(s.version, 3);
        assert_eq!(s.families[0].files[0].face, Face::BoldItalic);
        assert_eq!(s.families[0].sample.as_deref(), Some("abc"));
        assert!(parse_src("version = 1\n[[family]]\nid = 1").is_err());
    }

    #[test]
    fn real_src_parses() {
        let t = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../apps/fonts/catalogue.src.toml"
        ))
        .unwrap();
        assert!(!parse_src(&t).unwrap().families.is_empty());
    }

    #[test]
    fn names() {
        assert_eq!(
            font_file_name("Lora", Face::Medium, "https://e.org/a/Lora-Foo.TTF?raw=1").unwrap(),
            "Lora-SemiBold.ttf"
        );
        assert_eq!(
            font_file_name(
                "Andada Pro",
                Face::Regular,
                "https://e.org/AndadaPro-Regular.otf"
            )
            .unwrap(),
            "Andada Pro-Regular.otf"
        );
        assert!(font_file_name("A", Face::Bold, "https://e.org/noext").is_err());
        assert_eq!(licence_file_name("Lora"), "Lora-LICENSE.txt");
    }

    #[test]
    fn preview_fit() {
        // 100x20 image with ink in rows 2..6 -> centred in 64 rows, left-aligned, white elsewhere.
        let mut src = vec![255u8; 100 * 20];
        for y in 2..6 {
            src[y * 100 + 3] = 0;
        }
        let out = fit_preview(&src, 100, 20);
        assert_eq!(out.len(), 560 * 64);
        let rows: Vec<usize> = (0..64)
            .filter(|&y| out[y * 560..(y + 1) * 560].iter().any(|&p| p < 200))
            .collect();
        assert_eq!(rows, vec![30, 31, 32, 33]);
        assert_eq!(out[30 * 560 + 3], 0);
        // Wider/taller than the box is cropped, not a panic.
        assert_eq!(fit_preview(&vec![0u8; 600 * 70], 600, 70).len(), 560 * 64);
    }

    #[test]
    fn time() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
