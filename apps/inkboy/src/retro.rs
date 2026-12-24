//! RetroAchievements (retroachievements.org): logging in, a game's achievements and those
//! already earned, and earning them, as its own client library rcheevos asks the server
//! (`dorequest.php`).
//!
//! A game is known by the MD5 of its file. Its achievements (only the official ones) and
//! what was earned are kept in `ra/` in the app's data folder, so they work offline too: an
//! achievement earned offline is sent the next time the game is opened online, with how
//! long ago it was earned. Achievements are earned in softcore only (Inkboy has save files,
//! rewind and fast forward), and not while a cheat is on. The password is sent once, to log
//! in; only the token the server gives back is kept.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use rosie_app::rosie_ui::canvas::GreyImage;
use serde::{Deserialize, Serialize};

use crate::shelf::{write_atomic, Game};

const SERVER: &str = "https://retroachievements.org/dorequest.php";
const MEDIA: &str = "https://media.retroachievements.org/Badge";
/// The version of rcheevos whose rules the conditions follow (see [`crate::cheevo`]).
const CLIENT_VERSION: &str = "12.5";

/// Who is logged in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    pub user: String,
    pub token: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Achievement {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub points: u32,
    pub badge: String,
    /// Its condition (see [`crate::cheevo`]).
    pub mem: String,
    pub earned: bool,
}

/// A game's achievements.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Set {
    pub game_id: u32,
    pub title: String,
    pub hash: String,
    pub achievements: Vec<Achievement>,
}

impl Set {
    pub fn earned(&self) -> (usize, u32) {
        let e = self.achievements.iter().filter(|a| a.earned);
        (e.clone().count(), e.map(|a| a.points).sum())
    }
    pub fn points(&self) -> u32 {
        self.achievements.iter().map(|a| a.points).sum()
    }
}

/// What the thread of a game's achievements tells.
pub enum News {
    /// The achievements (again, when what was kept is brought up to date).
    Set(Set),
    /// An achievement's picture (64 by 64 greys).
    Badge(String, GreyImage),
    /// The game has no achievements, or is not known to the server.
    None,
    /// The server said no: logged out (an old token), or something else.
    Refused(String),
}

/// An achievement earned and not yet told to the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub id: u32,
    pub hash: String,
    /// When (seconds since 1970).
    pub when: u64,
}

fn dir(data: &Path) -> PathBuf {
    data.join("ra")
}

pub fn load_login(data: &Path) -> Option<Login> {
    let b = std::fs::read(dir(data).join("login.json")).ok()?;
    serde_json::from_slice(&b).ok()
}

pub fn save_login(data: &Path, l: &Login) {
    write_atomic(
        &dir(data).join("login.json"),
        &serde_json::to_vec(l).unwrap_or_default(),
    );
}

pub fn forget_login(data: &Path) {
    let _ = std::fs::remove_file(dir(data).join("login.json"));
}

// ---- MD5 (RFC 1321): how the server knows a game.

pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64)
        .map(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32)
        .collect();
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (
        0x6745_2301u32,
        0xefcd_ab89u32,
        0x98ba_dcfeu32,
        0x1032_5476u32,
    );
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk
            .chunks(4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
            .collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

// ---- The server.

/// What asks the server: a form of fields in, the JSON answer out. `Err` with a reason the
/// server gave, or `None` for no answer (offline).
pub type Ask<'a> = &'a dyn Fn(&[(&str, &str)]) -> Result<serde_json::Value, Option<String>>;

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(concat!(
            "Inkboy/",
            env!("CARGO_PKG_VERSION"),
            " (Linux; PocketBook) rosie-inkboy"
        ))
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
}

fn ask_server(
    agent: &ureq::Agent,
    form: &[(&str, &str)],
) -> Result<serde_json::Value, Option<String>> {
    if crate::art::now_s() < crate::art::CLOCK_SET_AFTER {
        return Err(None);
    }
    let resp = match agent.post(SERVER).send_form(form) {
        Ok(r) => r,
        // The server answers a refusal with a JSON body too.
        Err(ureq::Error::Status(_, r)) => r,
        Err(_) => return Err(None),
    };
    let mut body = Vec::new();
    resp.into_reader()
        .take(16 << 20)
        .read_to_end(&mut body)
        .map_err(|_| None)?;
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|_| None)?;
    if v["Success"].as_bool() == Some(false) {
        let why = v["Error"]
            .as_str()
            .unwrap_or("The server said no.")
            .to_string();
        return Err(Some(why));
    }
    Ok(v)
}

/// Log in with a password, now: the token to keep.
pub fn log_in_now(user: &str, password: &str) -> Result<Login, String> {
    let agent = agent();
    match ask_server(&agent, &[("r", "login2"), ("u", user), ("p", password)]) {
        Ok(v) => match v["Token"].as_str() {
            Some(t) if !t.is_empty() => Ok(Login {
                user: v["User"].as_str().unwrap_or(user).to_string(),
                token: t.to_string(),
            }),
            _ => Err("NO TOKEN CAME BACK".to_string()),
        },
        Err(Some(why)) => Err(why),
        Err(None) => Err("OFFLINE".to_string()),
    }
}

/// Log in with a password, on a thread of its own.
pub fn log_in(user: String, password: String) -> Receiver<Result<Login, String>> {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new()
        .name("inkboy-ra-login".into())
        .spawn(move || {
            let _ = tx.send(log_in_now(&user, &password));
        });
    rx
}

fn set_file(data: &Path, hash: &str) -> PathBuf {
    dir(data).join("games").join(format!("{hash}.json"))
}

fn pending_file(data: &Path) -> PathBuf {
    dir(data).join("pending.json")
}

pub fn load_pending(data: &Path) -> Vec<Pending> {
    std::fs::read(pending_file(data))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_pending(data: &Path, p: &[Pending]) {
    write_atomic(
        &pending_file(data),
        &serde_json::to_vec(p).unwrap_or_default(),
    );
}

/// The kept set of a game (with what was earned).
pub fn kept_set(data: &Path, hash: &str) -> Option<Set> {
    let mut set: Set = serde_json::from_slice(&std::fs::read(set_file(data, hash)).ok()?).ok()?;
    // One kept before the server's notes were left out.
    set.achievements.retain(|a| is_achievement(a.id));
    Some(set)
}

/// The server's notes to the player come in a set as achievements that are true at once,
/// numbered from here: "Warning: Unknown Emulator" (it does not know Inkboy), "Unsupported
/// Game Version" (it knows the game, not this file of it).
const NOTES_FROM: u32 = 101_000_000;

/// Whether `id` is an achievement of the game, not a note of the server's: those popped up
/// as an achievement earned, worth nothing, each time a game started.
fn is_achievement(id: u32) -> bool {
    id < NOTES_FROM
}

pub fn keep_set(data: &Path, set: &Set) {
    write_atomic(
        &set_file(data, &set.hash),
        &serde_json::to_vec(set).unwrap_or_default(),
    );
}

/// The fields of an award, with its signature (as rcheevos signs it).
fn award_form(login: &Login, id: u32, hash: &str, ago: u64) -> Vec<(String, String)> {
    let mut sig = format!("{id}{}0", login.user);
    if ago > 0 {
        sig.push_str(&format!("{id}{ago}"));
    }
    let mut f = vec![
        ("r".to_string(), "awardachievement".to_string()),
        ("u".into(), login.user.clone()),
        ("t".into(), login.token.clone()),
        ("a".into(), id.to_string()),
        ("h".into(), "0".into()),
        ("m".into(), hash.to_string()),
    ];
    if ago > 0 {
        f.push(("o".into(), ago.to_string()));
    }
    f.push(("v".into(), hex(&md5(sig.as_bytes()))));
    f
}

/// Tell the server of an earned achievement; `Ok` when it has it (or had it already).
fn award(ask: Ask, login: &Login, p: &Pending, now: u64) -> Result<(), Option<String>> {
    let ago = now.saturating_sub(p.when);
    // Earned just now: no time to say.
    let ago = if ago < 10 { 0 } else { ago };
    let form = award_form(login, p.id, &p.hash, ago);
    let fields: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    match ask(&fields) {
        Ok(_) => Ok(()),
        Err(Some(why)) if why.to_lowercase().contains("already") => Ok(()),
        Err(e) => Err(e),
    }
}

/// Send what is waiting to be sent; what could not be stays.
fn send_pending(data: &Path, ask: Ask, login: &Login, now: u64) {
    let mut left = Vec::new();
    for p in load_pending(data) {
        if let Err(None) = award(ask, login, &p, now) {
            left.push(p);
        }
    }
    save_pending(data, &left);
}

/// An achievement earned: sent on a thread of its own, or kept to send later.
pub fn earn(data: &Path, login: Login, id: u32, hash: String, net: bool) {
    let data = data.to_path_buf();
    let now = crate::art::now_s();
    let p = Pending {
        id,
        hash,
        when: now,
    };
    let _ = std::thread::Builder::new()
        .name("inkboy-ra-award".into())
        .spawn(move || {
            let agent = agent();
            let ask = |f: &[(&str, &str)]| ask_server(&agent, f);
            if net && award(&ask, &login, &p, now).is_ok() {
                return;
            }
            let mut all = load_pending(&data);
            all.push(p);
            save_pending(&data, &all);
        });
}

/// The achievements of the game, from the server (`None`: offline).
fn fetch_set(ask: Ask, login: &Login, hash: &str) -> Result<Option<Set>, String> {
    let id = match ask(&[("r", "gameid"), ("m", hash)]) {
        Ok(v) => v["GameID"].as_u64().unwrap_or(0) as u32,
        Err(Some(why)) => return Err(why),
        Err(None) => return Ok(None),
    };
    if id == 0 {
        return Ok(Some(Set {
            hash: hash.to_string(),
            ..Set::default()
        }));
    }
    let g = id.to_string();
    let patch = match ask(&[
        ("r", "patch"),
        ("u", &login.user),
        ("t", &login.token),
        ("g", &g),
    ]) {
        Ok(v) => v,
        Err(Some(why)) => return Err(why),
        Err(None) => return Ok(None),
    };
    let pd = &patch["PatchData"];
    let mut set = Set {
        game_id: id,
        title: pd["Title"].as_str().unwrap_or("").to_string(),
        hash: hash.to_string(),
        achievements: Vec::new(),
    };
    for a in pd["Achievements"].as_array().into_iter().flatten() {
        // Official ones only (3); unofficial are 5. Not the server's own notes either.
        if a["Flags"].as_u64() != Some(3) || !is_achievement(a["ID"].as_u64().unwrap_or(0) as u32) {
            continue;
        }
        set.achievements.push(Achievement {
            id: a["ID"].as_u64().unwrap_or(0) as u32,
            title: a["Title"].as_str().unwrap_or("").to_string(),
            description: a["Description"].as_str().unwrap_or("").to_string(),
            points: a["Points"].as_u64().unwrap_or(0) as u32,
            badge: a["BadgeName"].as_str().unwrap_or("").to_string(),
            mem: a["MemAddr"].as_str().unwrap_or("").to_string(),
            earned: false,
        });
    }
    let session = ask(&[
        ("r", "startsession"),
        ("u", &login.user),
        ("t", &login.token),
        ("g", &g),
        ("h", "0"),
        ("m", hash),
        ("l", CLIENT_VERSION),
    ]);
    if let Ok(v) = session {
        let mut earned = BTreeSet::new();
        for key in ["Unlocks", "HardcoreUnlocks"] {
            for u in v[key].as_array().into_iter().flatten() {
                earned.insert(u["ID"].as_u64().unwrap_or(0) as u32);
            }
        }
        for a in &mut set.achievements {
            a.earned = earned.contains(&a.id);
        }
    }
    Ok(Some(set))
}

fn badge_file(data: &Path, name: &str) -> PathBuf {
    dir(data).join("badges").join(format!("{name}.png"))
}

/// An achievement's picture as greys, from a PNG.
fn decode_badge(bytes: &[u8]) -> Option<GreyImage> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let ch = info.color_type.samples();
    let mut pixels = Vec::with_capacity(w * h);
    for i in 0..w * h {
        let p = &buf[i * ch..i * ch + ch];
        let (v, a) = match ch {
            1 => (p[0] as u32, 255),
            2 => (p[0] as u32, p[1] as u32),
            3 => (
                (p[0] as u32 * 30 + p[1] as u32 * 59 + p[2] as u32 * 11) / 100,
                255,
            ),
            _ => (
                (p[0] as u32 * 30 + p[1] as u32 * 59 + p[2] as u32 * 11) / 100,
                p[3] as u32,
            ),
        };
        pixels.push(((v * a + 255 * (255 - a)) / 255) as u8);
    }
    Some(GreyImage {
        width: w as u32,
        height: h as u32,
        pixels,
    })
}

/// An achievement's picture, kept or fetched (and kept).
fn badge(data: &Path, name: &str, net: bool, agent: &ureq::Agent) -> Option<GreyImage> {
    let file = badge_file(data, name);
    if let Some(img) = std::fs::read(&file).ok().and_then(|b| decode_badge(&b)) {
        return Some(img);
    }
    if !net || name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let bytes = crate::art::fetch(agent, &format!("{MEDIA}/{name}.png"), 1 << 20).ok()?;
    let img = decode_badge(&bytes)?;
    write_atomic(&file, &bytes);
    Some(img)
}

/// The game's file hashed, its achievements (kept at once, then from the server), and their
/// pictures, on a thread of their own. Waiting awards are sent first.
pub fn start(game: Game, data: &Path, login: Login, net: bool) -> Receiver<News> {
    let data = data.to_path_buf();
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new()
        .name("inkboy-ra".into())
        .spawn(move || {
            let Some(bytes) = game.path.as_ref().and_then(|p| std::fs::read(p).ok()) else {
                let _ = tx.send(News::None);
                return;
            };
            let hash = hex(&md5(&bytes));
            drop(bytes);
            let agent = agent();
            let ask = |f: &[(&str, &str)]| ask_server(&agent, f);
            let mut set = kept_set(&data, &hash);
            if let Some(s) = &set {
                if tx.send(News::Set(s.clone())).is_err() {
                    return;
                }
            }
            if net {
                send_pending(&data, &ask, &login, crate::art::now_s());
                match fetch_set(&ask, &login, &hash) {
                    Ok(Some(mut fresh)) => {
                        // Earned here offline, not yet told: still earned.
                        let waiting: BTreeSet<u32> =
                            load_pending(&data).iter().map(|p| p.id).collect();
                        for a in &mut fresh.achievements {
                            a.earned |= waiting.contains(&a.id);
                        }
                        keep_set(&data, &fresh);
                        if tx.send(News::Set(fresh.clone())).is_err() {
                            return;
                        }
                        set = Some(fresh);
                    }
                    Ok(None) => {}
                    Err(why) => {
                        let _ = tx.send(News::Refused(why));
                        return;
                    }
                }
            }
            let Some(set) = set.filter(|s| !s.achievements.is_empty()) else {
                let _ = tx.send(News::None);
                return;
            };
            for a in &set.achievements {
                if let Some(img) = badge(&data, &a.badge, net, &agent) {
                    if tx.send(News::Badge(a.badge.clone(), img)).is_err() {
                        return;
                    }
                }
            }
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_is_md5() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(
            hex(&md5(b"The quick brown fox jumps over the lazy dog")),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
        let long = vec![b'a'; 1000];
        assert_eq!(hex(&md5(&long)), "cabe45dcc9ae5b66ba86600cca6b8ba8");
    }

    #[test]
    fn an_award_is_signed_as_rcheevos_signs_it() {
        let l = Login {
            user: "Player".into(),
            token: "tok".into(),
        };
        let f = award_form(&l, 1234, "abc", 0);
        let v = &f.iter().find(|(k, _)| k == "v").unwrap().1;
        assert_eq!(*v, hex(&md5(b"1234Player0")));
        let f = award_form(&l, 1234, "abc", 90);
        let v = &f.iter().find(|(k, _)| k == "v").unwrap().1;
        assert_eq!(*v, hex(&md5(b"1234Player0123490")));
        assert!(f.iter().any(|(k, v)| k == "o" && v == "90"));
    }

    #[test]
    fn a_set_comes_with_what_was_earned() {
        let l = Login {
            user: "Player".into(),
            token: "tok".into(),
        };
        let ask = |f: &[(&str, &str)]| -> Result<serde_json::Value, Option<String>> {
            let r = f.iter().find(|(k, _)| *k == "r").unwrap().1;
            Ok(match r {
                "gameid" => serde_json::json!({"Success": true, "GameID": 77}),
                "patch" => {
                    serde_json::json!({"Success": true, "PatchData": {"ID": 77, "Title": "Lantern Cove",
                    "Achievements": [
                        {"ID": 1, "Title": "First Light", "Description": "Light it", "Points": 5, "BadgeName": "00001", "MemAddr": "0xH0001=1", "Flags": 3},
                        {"ID": 2, "Title": "Draft", "Description": "", "Points": 0, "BadgeName": "00002", "MemAddr": "0xH0002=1", "Flags": 5},
                        {"ID": 3, "Title": "Deep Water", "Description": "Swim", "Points": 10, "BadgeName": "00003", "MemAddr": "0xH0003=1", "Flags": 3},
                        {"ID": 101000001, "Title": "Warning: Unknown Emulator", "Description": "", "Points": 0, "BadgeName": "00000", "MemAddr": "1=1", "Flags": 3}
                    ]}})
                }
                "startsession" => {
                    serde_json::json!({"Success": true, "Unlocks": [{"ID": 3, "When": 1}], "HardcoreUnlocks": []})
                }
                r => panic!("{r}"),
            })
        };
        let set = fetch_set(&ask, &l, "abc").unwrap().unwrap();
        assert_eq!(set.title, "Lantern Cove");
        assert_eq!(
            set.achievements.len(),
            2,
            "the unofficial one and the server's note are left out"
        );
        assert_eq!(set.earned(), (1, 10));
        assert_eq!(set.points(), 15);
        let refused = |_: &[(&str, &str)]| -> Result<serde_json::Value, Option<String>> {
            Err(Some("Invalid token".into()))
        };
        assert_eq!(fetch_set(&refused, &l, "abc"), Err("Invalid token".into()));
    }
}
