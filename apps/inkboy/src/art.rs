//! A game's art: its logo for the label above the picture, and its box for the shelf of
//! games, from the libretro thumbnail collection (github.com/libretro-thumbnails), fetched
//! once and kept.
//!
//! The pictures there are named after the No-Intro name of the game ("Pokemon - Red Version
//! (USA, Europe) (SGB Enhanced)"), which is what most game files are called. A file of that
//! name is asked for straight away. Otherwise the list of the collection's names is fetched
//! (and kept) and the game is looked for in it by the words of its file name, then by the
//! title in its header. A game without art of a kind is asked about again a week later.
//! Nothing is fetched while the reader is offline, and nothing waits for it: the art arrives
//! while the game plays, or while the shelf is looked at.

use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use rosie_app::rosie_ui::canvas::GreyImage;

use crate::shelf::{clean_name, write_atomic, Game};

const RAW: &str = "https://raw.githubusercontent.com/libretro-thumbnails";
const API: &str = "https://api.github.com/repos/libretro-thumbnails";
const GB: &str = "Nintendo_-_Game_Boy";
const GBC: &str = "Nintendo_-_Game_Boy_Color";
const GBA: &str = "Nintendo_-_Game_Boy_Advance";

/// Where to look for a game's art, the likeliest first.
pub fn repos(color: bool, advance: bool) -> &'static [&'static str] {
    match (advance, color) {
        (true, _) => &[GBA],
        (_, true) => &[GBC, GB],
        _ => &[GB, GBC],
    }
}
/// A game found to have no art is asked about again after this long (s).
const NONE_FOR_S: u64 = 7 * 24 * 3600;
/// A list of names is fetched again after this long (s).
const LIST_FOR_S: u64 = 30 * 24 * 3600;
const MAX_PICTURE: usize = 8 << 20;
const MAX_LIST: usize = 16 << 20;
/// Before this (2024-01-01) the clock is taken as not set: certificates cannot be checked.
pub(crate) const CLOCK_SET_AFTER: u64 = 1_704_067_200;

/// What the art is, and its picture: greys, white where it was transparent.
#[derive(Clone, Debug)]
pub enum Art {
    /// The game's name as drawn on its box: shown alone.
    Logo(GreyImage),
    /// The front of the box: shown beside the name.
    Cover(GreyImage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Logo,
    Cover,
}

impl Kind {
    fn dir(self) -> &'static str {
        match self {
            Kind::Logo => "Named_Logos",
            Kind::Cover => "Named_Boxarts",
        }
    }
    fn file(self) -> &'static str {
        match self {
            Kind::Logo => "logo.png",
            Kind::Cover => "cover.png",
        }
    }
    fn none(self) -> &'static str {
        match self {
            Kind::Logo => "logo.none",
            Kind::Cover => "cover.none",
        }
    }
}

impl Art {
    pub fn image(&self) -> &GreyImage {
        match self {
            Art::Logo(i) | Art::Cover(i) => i,
        }
    }
}

/// Why nothing came back from the net.
#[derive(Debug, PartialEq, Eq)]
pub enum NetError {
    /// The address has nothing (404).
    NotThere,
    /// No connection, or the server failed: try another time.
    Offline,
}

/// Fetches a URL's body.
pub type Get<'a> = &'a dyn Fn(&str, usize) -> Result<Vec<u8>, NetError>;

pub(crate) fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(concat!(
            "rosie-inkboy/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/tahuffman1s/rosie-apps)"
        ))
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(40))
        .build()
}

fn stem(game: &Game) -> Option<String> {
    Some(
        Path::new(game.path.as_ref()?)
            .file_stem()?
            .to_string_lossy()
            .to_string(),
    )
}

/// The title in a game file's header, read from the file.
pub fn header_title(path: &Path) -> String {
    let mut head = [0u8; 0x150];
    let ok = std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head));
    if ok.is_err() {
        return String::new();
    }
    head[0x134..0x144]
        .iter()
        .take_while(|b| **b != 0)
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|b| *b as char)
        .collect()
}

/// The boxes of `games`, one after the other on a thread of their own, each
/// made small enough for the shelf. Only what was kept when `net` is off.
pub fn boxes(games: Vec<Game>, data: &Path, net: bool) -> Receiver<(String, Art)> {
    let dir = data.join("art");
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new()
        .name("inkboy-boxes".into())
        .spawn(move || {
            let agent = agent();
            let online = |url: &str, max: usize| fetch(&agent, url, max);
            let offline = |_: &str, _: usize| Err(NetError::Offline);
            let get: Get = if net { &online } else { &offline };
            for game in games {
                let (Some(stem), Some(path)) = (stem(&game), game.path.as_ref()) else {
                    continue;
                };
                let title = header_title(path);
                // The box, where there is one.
                for (kind, w, h) in [(Kind::Cover, 340, 380)] {
                    let Some(art) = find(
                        &dir,
                        &game.key,
                        &stem,
                        &title,
                        repos(game.color, game.advance),
                        &[kind],
                        now_s(),
                        get,
                    ) else {
                        continue;
                    };
                    let small = match art {
                        Art::Cover(i) => Art::Cover(shrink(&i, w, h)),
                        Art::Logo(i) => Art::Logo(shrink(&i, w, h)),
                    };
                    if tx.send((game.key.clone(), small)).is_err() {
                        return;
                    }
                }
            }
        });
    rx
}

/// A picture made smaller (never bigger) to fit `w` by `h`, each dot the average of what
/// it covers.
pub fn shrink(img: &GreyImage, w: u32, h: u32) -> GreyImage {
    let scale = (w as f32 / img.width as f32).min(h as f32 / img.height as f32);
    if scale >= 1.0 || img.width == 0 || img.height == 0 {
        return img.clone();
    }
    let (nw, nh) = (
        ((img.width as f32 * scale) as u32).max(1),
        ((img.height as f32 * scale) as u32).max(1),
    );
    let (iw, ih) = (img.width as usize, img.height as usize);
    let mut pixels = Vec::with_capacity((nw * nh) as usize);
    for y in 0..nh as usize {
        let (y0, y1) = (
            y * ih / nh as usize,
            ((y + 1) * ih / nh as usize).max(y * ih / nh as usize + 1),
        );
        for x in 0..nw as usize {
            let (x0, x1) = (
                x * iw / nw as usize,
                ((x + 1) * iw / nw as usize).max(x * iw / nw as usize + 1),
            );
            let (mut sum, mut n) = (0u32, 0u32);
            for yy in y0..y1.min(ih) {
                for xx in x0..x1.min(iw) {
                    sum += img.pixels[yy * iw + xx] as u32;
                    n += 1;
                }
            }
            pixels.push((sum / n.max(1)) as u8);
        }
    }
    GreyImage {
        width: nw,
        height: nh,
        pixels,
    }
}

pub(crate) fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub(crate) fn fetch(agent: &ureq::Agent, url: &str, max: usize) -> Result<Vec<u8>, NetError> {
    if now_s() < CLOCK_SET_AFTER {
        return Err(NetError::Offline);
    }
    match agent.get(url).call() {
        Ok(resp) => {
            let mut v = Vec::new();
            resp.into_reader()
                .take(max as u64 + 1)
                .read_to_end(&mut v)
                .map_err(|_| NetError::Offline)?;
            if v.len() > max {
                return Err(NetError::NotThere);
            }
            Ok(v)
        }
        Err(ureq::Error::Status(404, _)) => Err(NetError::NotThere),
        Err(_) => Err(NetError::Offline),
    }
}

/// The art kept for a game, or found and fetched (and kept): the first of `kinds` that
/// there is. See the module text.
#[allow(clippy::too_many_arguments)]
pub fn find(
    dir: &Path,
    key: &str,
    stem: &str,
    title: &str,
    repos: &[&str],
    kinds: &[Kind],
    now: u64,
    get: Get,
) -> Option<Art> {
    let kept = |k: Kind| -> Option<Art> {
        std::fs::read(dir.join(format!("{key}.{}", k.file())))
            .ok()
            .and_then(|b| decode(k, &b))
    };
    let mut lists: Vec<(String, Option<Vec<String>>)> = Vec::new();
    for (i, &kind) in kinds.iter().enumerate() {
        if let Some(art) = kept(kind) {
            return Some(art);
        }
        let none = dir.join(format!("{key}.{}", kind.none()));
        let asked = std::fs::read_to_string(&none)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok());
        if asked.is_some_and(|t| now.saturating_sub(t) < NONE_FOR_S) {
            continue;
        }
        match look(dir, key, stem, title, repos, kind, now, get, &mut lists) {
            Ok(Some(art)) => return Some(art),
            Ok(None) => write_atomic(&none, now.to_string().as_bytes()),
            // Offline: what was kept of the other kinds, if anything.
            Err(()) => return kinds[i + 1..].iter().find_map(|k| kept(*k)),
        }
    }
    None
}

/// One kind of art, fetched: `Ok(None)` when it was asked about everywhere and there is
/// none, `Err` when not everything could be asked.
#[allow(clippy::too_many_arguments)]
fn look(
    dir: &Path,
    key: &str,
    stem: &str,
    title: &str,
    repos: &[&str],
    kind: Kind,
    now: u64,
    get: Get,
    lists: &mut Vec<(String, Option<Vec<String>>)>,
) -> Result<Option<Art>, ()> {
    let keep = |bytes: &[u8]| -> Option<Art> {
        let art = decode(kind, bytes)?;
        write_atomic(&dir.join(format!("{key}.{}", kind.file())), bytes);
        Some(art)
    };
    // The file name as it is: a game called by its No-Intro name.
    for repo in repos {
        match get(&url(repo, kind, stem), MAX_PICTURE) {
            Ok(bytes) => {
                if let Some(art) = keep(&bytes) {
                    return Ok(Some(art));
                }
            }
            Err(NetError::Offline) => return Err(()),
            Err(NetError::NotThere) => {}
        }
    }
    // Else by the words of its name in the list of names.
    let mut all = true;
    for repo in repos {
        let id = format!("{repo}.{}", kind.dir());
        if !lists.iter().any(|(i, _)| *i == id) {
            let list = names(dir, repo, kind, now, get);
            lists.push((id.clone(), list));
        }
        let Some((_, list)) = lists.iter().find(|(i, _)| *i == id) else {
            continue;
        };
        let Some(list) = list else {
            all = false;
            continue;
        };
        let Some(name) = best(list, &clean_name(stem)).or_else(|| best(list, title)) else {
            continue;
        };
        match get(&url(repo, kind, name), MAX_PICTURE) {
            Ok(bytes) => {
                if let Some(art) = keep(&bytes) {
                    return Ok(Some(art));
                }
            }
            Err(NetError::Offline) => return Err(()),
            Err(NetError::NotThere) => {}
        }
    }
    if all {
        Ok(None)
    } else {
        Err(())
    }
}

/// The address of a picture. The collection writes `&*/:`<>?\|` in names as `_`.
fn url(repo: &str, kind: Kind, name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| if "&*/:`<>?\\|\"".contains(c) { '_' } else { c })
        .collect();
    format!("{RAW}/{repo}/master/{}/{}.png", kind.dir(), escape(&safe))
}

/// A path segment for a URL: everything but letters, digits and `-._~` as `%XX`.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The names of the pictures of one kind in a repository (without `.png`): kept, or
/// fetched from GitHub's listing of the folder. `None` when they could not be had.
fn names(dir: &Path, repo: &str, kind: Kind, now: u64, get: Get) -> Option<Vec<String>> {
    let file = dir.join(format!("{repo}.{}.txt", kind.dir()));
    if let Ok(text) = std::fs::read_to_string(&file) {
        let mut lines = text.lines();
        let at = lines
            .next()
            .and_then(|l| l.parse::<u64>().ok())
            .unwrap_or(0);
        if now.saturating_sub(at) < LIST_FOR_S {
            return Some(lines.map(str::to_string).collect());
        }
    }
    // The top of the repository, for the folder's tree; then the folder.
    let tree = |url: &str| -> Result<serde_json::Value, NetError> {
        let bytes = get(url, MAX_LIST)?;
        serde_json::from_slice(&bytes).map_err(|_| NetError::Offline)
    };
    let found = (|| {
        let top = tree(&format!("{API}/{repo}/git/trees/master"))?;
        let sha = top["tree"]
            .as_array()
            .and_then(|t| t.iter().find(|e| e["path"] == kind.dir()))
            .and_then(|e| e["sha"].as_str());
        let Some(sha) = sha else {
            // The repository has no pictures of this kind.
            return Ok(Vec::new());
        };
        let folder = tree(&format!("{API}/{repo}/git/trees/{sha}"))?;
        Ok(folder["tree"]
            .as_array()
            .map(|t| {
                t.iter()
                    .filter_map(|e| e["path"].as_str()?.strip_suffix(".png"))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default())
    })();
    match found {
        Ok(list) => {
            let mut text = now.to_string();
            for n in &list {
                text.push('\n');
                text.push_str(n);
            }
            write_atomic(&file, text.as_bytes());
            Some(list)
        }
        Err(NetError::NotThere) => Some(Vec::new()),
        Err(NetError::Offline) => None,
    }
}

/// Lower-case words of letters and digits, outside brackets.
fn words(s: &str) -> Vec<String> {
    clean_name(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect()
}

/// The name in `list` that holds every word of `query`: the one with the fewest other
/// words, from the USA or the world before Europe and the rest, the first release before
/// later revisions.
pub fn best<'a>(list: &'a [String], query: &str) -> Option<&'a str> {
    let q = words(query);
    if q.is_empty() {
        return None;
    }
    let region = |n: &str| {
        let tags = n.to_lowercase();
        if tags.contains("(usa") || tags.contains("world") {
            0
        } else if tags.contains("europe") {
            1
        } else {
            2
        }
    };
    list.iter()
        .filter(|n| {
            let w = words(n);
            q.iter().all(|x| w.contains(x))
        })
        .min_by_key(|n| (words(n).len(), region(n), n.contains("(Rev"), n.len()))
        .map(|s| s.as_str())
}

/// A PNG as greys (a screenshot, for the album).
pub fn grey_png(bytes: &[u8]) -> Option<GreyImage> {
    match decode(Kind::Cover, bytes)? {
        Art::Cover(img) | Art::Logo(img) => Some(img),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

/// A picture of the collection as greys on white. A logo loses the transparent space
/// around it, so it fills the room it is given.
fn decode(kind: Kind, bytes: &[u8]) -> Option<Art> {
    let mut d =
        png::Decoder::new_with_limits(std::io::Cursor::new(bytes), png::Limits { bytes: 64 << 20 });
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let data = &buf[..info.buffer_size()];
    let luma =
        |r: u8, g: u8, b: u8| ((r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000) as u8;
    // Grey and coverage of every pixel.
    let px: Vec<(u8, u8)> = match info.color_type {
        png::ColorType::Grayscale => data.iter().map(|v| (*v, 255)).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).map(|p| (p[0], p[1])).collect(),
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .map(|p| (luma(p[0], p[1], p[2]), 255))
            .collect(),
        png::ColorType::Rgba => data
            .chunks_exact(4)
            .map(|p| (luma(p[0], p[1], p[2]), p[3]))
            .collect(),
        png::ColorType::Indexed => return None,
    };
    if w == 0 || h == 0 || px.len() != w * h {
        return None;
    }
    // What is drawn at all (not transparent).
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if px[y * w + x].1 > 24 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let pixels = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (y, x)))
        .map(|(y, x)| {
            let (v, a) = px[y * w + x];
            ((v as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8
        })
        .collect();
    let img = GreyImage {
        width: (x1 - x0) as u32,
        height: (y1 - y0) as u32,
        pixels,
    };
    Some(match kind {
        Kind::Logo => Art::Logo(img),
        Kind::Cover => Art::Cover(img),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn png_of(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(rgba).unwrap();
        out
    }

    /// A logo of 2 by 1 black pixels in the middle of a transparent 6 by 5.
    fn logo() -> Vec<u8> {
        let mut px = vec![0u8; 6 * 5 * 4];
        for x in [2, 3] {
            px[(2 * 6 + x) * 4 + 3] = 255;
        }
        png_of(6, 5, &px)
    }

    fn list() -> Vec<String> {
        [
            "Pokemon - Blue Version (USA, Europe) (SGB Enhanced)",
            "Pokemon - Red Version (USA, Europe) (SGB Enhanced)",
            "Pokemon - Rote Edition (Germany) (SGB Enhanced)",
            "Pokemon Pinball (Europe) (Rumble Version) (SGB Enhanced)",
            "Tetris (Japan) (En)",
            "Tetris (World) (Rev 1)",
            "Tetris (World)",
            "Tetris 2 (USA)",
            "Tetris Blast (USA, Europe) (SGB Enhanced)",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn a_name_is_found_by_its_words() {
        let l = list();
        assert_eq!(
            best(&l, "Pokemon Red"),
            Some("Pokemon - Red Version (USA, Europe) (SGB Enhanced)")
        );
        assert_eq!(
            best(&l, "POKEMON RED"),
            Some("Pokemon - Red Version (USA, Europe) (SGB Enhanced)")
        );
        assert_eq!(best(&l, "tetris"), Some("Tetris (World)"));
        assert_eq!(best(&l, "Tetris 2"), Some("Tetris 2 (USA)"));
        assert_eq!(best(&l, "Pokemon Green"), None);
        assert_eq!(best(&l, "(USA)"), None);
    }

    #[test]
    fn addresses_are_written_as_the_collection_names_them() {
        assert_eq!(
            url(GB, Kind::Logo, "Mario & Yoshi: Go? (USA, Europe)"),
            "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy/master/Named_Logos/Mario%20_%20Yoshi_%20Go_%20%28USA%2C%20Europe%29.png"
        );
    }

    #[test]
    fn a_logo_loses_its_empty_space() {
        let Some(Art::Logo(img)) = decode(Kind::Logo, &logo()) else {
            panic!("a logo")
        };
        assert_eq!(
            (img.width, img.height, img.pixels.clone()),
            (2, 1, vec![0, 0])
        );
    }

    const L: [Kind; 2] = [Kind::Logo, Kind::Cover];

    #[test]
    fn the_shelf_gets_the_boxes_kept_without_the_net() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("art")).unwrap();
        std::fs::write(
            d.path().join("art/a.gb.cover.png"),
            png_of(1, 1, &[0, 0, 0, 255]),
        )
        .unwrap();
        let game = |key: &str| Game {
            path: Some(d.path().join(key)),
            name: key.into(),
            key: key.into(),
            color: false,
            advance: false,
        };
        let rx = boxes(
            vec![game("a.gb"), game("b.gb"), Game::practice()],
            d.path(),
            false,
        );
        let got: Vec<_> = rx.iter().collect();
        assert_eq!(got.len(), 1);
        assert!(matches!(&got[0], (k, Art::Cover(_)) if k == "a.gb"));
        // Nothing was asked, so nothing is marked as missing.
        assert!(!d.path().join("art/b.gb.cover.none").exists());
    }

    #[test]
    fn a_picture_is_made_smaller_to_fit() {
        let img = GreyImage {
            width: 4,
            height: 2,
            pixels: vec![0, 0, 255, 255, 0, 0, 255, 255],
        };
        let s = shrink(&img, 2, 2);
        assert_eq!((s.width, s.height, s.pixels), (2, 1, vec![0, 255]));
        assert_eq!(shrink(&img, 10, 10).width, 4);
    }

    #[test]
    fn art_is_fetched_once_by_name_or_from_the_list_and_kept() {
        let d = tempfile::tempdir().unwrap();
        let asked = RefCell::new(Vec::<String>::new());
        let top = br#"{"tree":[{"path":"Named_Logos","sha":"abc"}]}"#.to_vec();
        let folder = br#"{"tree":[{"path":"Pokemon - Red Version (USA, Europe) (SGB Enhanced).png"},{"path":"Tetris (World).png"}]}"#.to_vec();
        let get = |url: &str, _max: usize| -> Result<Vec<u8>, NetError> {
            asked.borrow_mut().push(url.to_string());
            if url.ends_with("Nintendo_-_Game_Boy/git/trees/master") {
                Ok(top.clone())
            } else if url.ends_with("/git/trees/abc") {
                Ok(folder.clone())
            } else if url.contains("Named_Logos/Pokemon%20-%20Red%20Version") {
                Ok(logo())
            } else {
                Err(NetError::NotThere)
            }
        };
        // Called by its No-Intro name: asked for straight away.
        let red = "Pokemon - Red Version (USA, Europe) (SGB Enhanced)";
        assert!(matches!(
            find(
                d.path(),
                "a.gb",
                red,
                "",
                repos(false, false),
                &L,
                2_000_000_000,
                &get
            ),
            Some(Art::Logo(_))
        ));
        assert_eq!(asked.borrow().len(), 1);
        // Kept: not asked again.
        assert!(matches!(
            find(
                d.path(),
                "a.gb",
                red,
                "",
                repos(false, false),
                &L,
                2_000_000_000,
                &get
            ),
            Some(Art::Logo(_))
        ));
        assert_eq!(asked.borrow().len(), 1);

        // Called otherwise: found in the list by its words.
        asked.borrow_mut().clear();
        assert!(matches!(
            find(
                d.path(),
                "b.gb",
                "pokemon_red",
                "",
                repos(false, false),
                &L,
                2_000_000_000,
                &get
            ),
            Some(Art::Logo(_))
        ));
        assert!(asked.borrow().iter().any(|u| u.ends_with("trees/abc")));

        // Nothing to be found: kept as such for a week (a box neither: the listing of
        // boxes is not there).
        asked.borrow_mut().clear();
        assert!(find(
            d.path(),
            "c.gb",
            "My Homebrew",
            "HOMEBREW",
            repos(false, false),
            &L,
            2_000_000_000,
            &get
        )
        .is_none());
        assert!(
            d.path().join("c.gb.logo.none").exists() && d.path().join("c.gb.cover.none").exists()
        );
        let n = asked.borrow().len();
        assert!(find(
            d.path(),
            "c.gb",
            "My Homebrew",
            "HOMEBREW",
            repos(false, false),
            &L,
            2_000_100_000,
            &get
        )
        .is_none());
        assert_eq!(asked.borrow().len(), n, "not asked again within the week");

        // Offline: nothing is kept, so it is asked again next time.
        let offline = |_: &str, _: usize| -> Result<Vec<u8>, NetError> { Err(NetError::Offline) };
        assert!(find(
            d.path(),
            "d.gb",
            "Tetris (World)",
            "",
            repos(false, false),
            &L,
            2_000_000_000,
            &offline
        )
        .is_none());
        assert!(!d.path().join("d.gb.logo.none").exists());
    }
}
