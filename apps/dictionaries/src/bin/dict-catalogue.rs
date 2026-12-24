//! Builds `catalogue.json` from `catalogue.src.toml` on the computer.
//!
//! ```text
//! cargo run -p rosie-dictionaries --release --bin dict-catalogue -- build \
//!     [--src apps/dictionaries/catalogue.src.toml] [--out apps/dictionaries/catalogue.json] \
//!     [--cache DIR] [--only id,id] [--jobs N] [--report FILE.md]
//! ```
//!
//! Every file is downloaded once (cached in `--cache`), checked against the publisher's own
//! checksum (FreeDict's SHA-512, Debian's SHA-256), unpacked with the app's code exactly as on
//! the device, opened with the reader's StarDict code and asked for a sample word. Entries
//! that fail are left out and listed.

use rosie_dictionaries::catalog::{Catalogue, Entry, Format};
use rosie_dictionaries::install::{about_text, dir_size, unpack_limits, Record};
use rosie_dictionaries::net::{Transport, UreqTransport};
use rosie_dictionaries::unpack;
use serde::Deserialize;
use sha2::{Digest, Sha256, Sha512};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

#[derive(Deserialize)]
struct Src {
    version: u32,
    freedict: FreedictSrc,
    #[serde(default)]
    debian: Vec<DebianSrc>,
}

#[derive(Deserialize)]
struct FreedictSrc {
    database: String,
    min_words: u64,
    exclude_status: Vec<String>,
    exclude: Vec<String>,
    /// Per-dictionary corrections, keyed by FreeDict name ("deu-eng").
    #[serde(default, rename = "override")]
    overrides: BTreeMap<String, Override>,
}

#[derive(Deserialize, Clone, Default)]
struct Override {
    licence: Option<String>,
    licence_url: Option<String>,
    /// Put before the attribution taken from the dictionary (e.g. what a licence requires).
    attribution_prefix: Option<String>,
}

#[derive(Deserialize, Clone)]
struct DebianSrc {
    id: String,
    name: String,
    description: String,
    from: String,
    to: String,
    edition: String,
    url: String,
    sha256: String,
    licence: String,
    licence_url: String,
    attribution: String,
    homepage: String,
    sample: String,
}

/// One file to check.
#[derive(Clone)]
struct Job {
    entry: Entry,
    /// ("sha512" | "sha256", hex) from the publisher.
    expect: (&'static str, String),
    /// Pick the licence and attribution from the unpacked files (FreeDict).
    detect: bool,
    over: Override,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("build") {
        eprintln!("usage: dict-catalogue build [--src F] [--out F] [--cache DIR] [--only ids] [--jobs N] [--report F]");
        std::process::exit(2);
    }
    let opt = |k: &str| args.windows(2).find(|w| w[0] == k).map(|w| w[1].clone());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_path = opt("--src")
        .map(PathBuf::from)
        .unwrap_or(root.join("catalogue.src.toml"));
    let out_path = opt("--out")
        .map(PathBuf::from)
        .unwrap_or(root.join("catalogue.json"));
    let cache = opt("--cache")
        .map(PathBuf::from)
        .unwrap_or(std::env::temp_dir().join("dict-catalogue-cache"));
    let only: Option<Vec<String>> =
        opt("--only").map(|s| s.split(',').map(str::to_string).collect());
    let jobs: usize = opt("--jobs").and_then(|s| s.parse().ok()).unwrap_or(4);
    let report = opt("--report").map(PathBuf::from);
    fs::create_dir_all(&cache).unwrap();

    let src: Src = toml::from_str(&fs::read_to_string(&src_path).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", src_path.display()));
    let t = UreqTransport::new();
    let mut todo: Vec<Job> = Vec::new();
    for d in &src.debian {
        todo.push(Job {
            entry: debian_entry(d),
            expect: ("sha256", d.sha256.clone()),
            detect: false,
            over: Override::default(),
        });
    }
    let db = get_bytes(&t, &src.freedict.database).expect("FreeDict database");
    todo.extend(freedict_jobs(&db, &src.freedict));
    if let Some(only) = &only {
        todo.retain(|j| only.contains(&j.entry.id));
    }
    eprintln!("{} dictionaries to check", todo.len());

    let queue = Mutex::new(todo.into_iter().enumerate().collect::<Vec<_>>());
    let done: Mutex<Vec<(usize, Result<Entry, String>)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            s.spawn(|| loop {
                let Some((i, job)) = queue.lock().unwrap().pop() else {
                    break;
                };
                let id = job.entry.id.clone();
                let r = check(&t, &cache, job);
                match &r {
                    Ok(e) => eprintln!(
                        "ok   {id}: {} words, {} -> {} bytes, {}, sample {:?}",
                        e.words, e.size, e.installed_size, e.licence, e.sample
                    ),
                    Err(m) => eprintln!("FAIL {id}: {m}"),
                }
                done.lock().unwrap().push((i, r));
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(i, _)| *i);
    let mut entries = Vec::new();
    let mut failed = Vec::new();
    for (_, r) in done {
        match r {
            Ok(e) => entries.push(e),
            Err(m) => failed.push(m),
        }
    }
    // Keep entries of a partial (--only) run from the existing catalogue.
    if only.is_some() {
        if let Ok(old) = fs::read(&out_path)
            .map_err(|e| e.to_string())
            .and_then(|b| Catalogue::parse(&b))
        {
            for e in old.dictionaries {
                if !entries.iter().any(|n| n.id == e.id) {
                    entries.push(e);
                }
            }
        }
    }
    entries.sort_by(|a, b| (!a.monolingual(), &a.id).cmp(&(!b.monolingual(), &b.id)));
    let cat = Catalogue {
        format: 1,
        version: src.version,
        generated: now_rfc3339(),
        dictionaries: entries,
    };
    let json = serde_json::to_vec_pretty(&cat).unwrap();
    Catalogue::parse(&json).expect("the generated catalogue parses");
    fs::write(&out_path, &json).unwrap();
    eprintln!(
        "wrote {} ({} dictionaries, {} failed)",
        out_path.display(),
        cat.dictionaries.len(),
        failed.len()
    );
    for f in &failed {
        eprintln!("  failed: {f}");
    }
    if let Some(r) = report {
        fs::write(&r, report_md(&cat, &failed)).unwrap();
    }
    if !failed.is_empty() {
        std::process::exit(1);
    }
}

fn debian_entry(d: &DebianSrc) -> Entry {
    Entry {
        id: d.id.clone(),
        name: d.name.clone(),
        from: d.from.clone(),
        to: d.to.clone(),
        description: d.description.clone(),
        source: "Debian".into(),
        edition: d.edition.clone(),
        format: Format::DictdDeb,
        urls: vec![d.url.clone()],
        size: 0,
        sha256: d.sha256.clone(),
        installed_size: 0,
        words: 0,
        licence: d.licence.clone(),
        licence_url: d.licence_url.clone(),
        attribution: d.attribution.clone(),
        homepage: d.homepage.clone(),
        sample: d.sample.clone(),
    }
}

fn freedict_jobs(db: &[u8], f: &FreedictSrc) -> Vec<Job> {
    let v: serde_json::Value = serde_json::from_slice(db).expect("FreeDict database JSON");
    let mut out = Vec::new();
    for d in v.as_array().into_iter().flatten() {
        let Some(name) = d["name"].as_str() else {
            continue;
        };
        let words: u64 = d["headwords"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let status = d["status"].as_str().unwrap_or("").to_lowercase();
        if words < f.min_words
            || f.exclude_status.iter().any(|s| status == s.to_lowercase())
            || f.exclude.iter().any(|x| x == name)
        {
            continue;
        }
        let Some((from, to)) = name.split_once('-') else {
            continue;
        };
        let Some(rel) = d["releases"]
            .as_array()
            .and_then(|r| r.iter().rev().find(|r| r["platform"] == "stardict"))
        else {
            continue;
        };
        let url = rel["URL"].as_str().unwrap_or("").to_string();
        if !url.starts_with("https://") || !url.ends_with(".tar.xz") {
            continue;
        }
        let edition = rel["version"].as_str().unwrap_or("").to_string();
        let homepage = d["sourceURL"].as_str().unwrap_or("").to_string();
        out.push(Job {
            entry: Entry {
                id: format!("freedict-{name}"),
                name: name.to_string(),
                from: from.into(),
                to: to.into(),
                description: String::new(),
                source: "FreeDict".into(),
                edition,
                format: Format::StardictTarXz,
                urls: vec![url],
                size: rel["size"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                sha256: String::new(),
                installed_size: 0,
                words,
                licence: String::new(),
                licence_url: String::new(),
                attribution: String::new(),
                homepage: if homepage.starts_with("http") {
                    homepage
                } else {
                    "https://freedict.org/".into()
                },
                sample: String::new(),
            },
            expect: (
                "sha512",
                rel["checksum"].as_str().unwrap_or("").to_lowercase(),
            ),
            detect: true,
            over: f.overrides.get(name).cloned().unwrap_or_default(),
        });
    }
    out
}

fn get_bytes(t: &dyn Transport, url: &str) -> Result<Vec<u8>, String> {
    let r = t.get(url, 0).map_err(|e| e.message())?;
    if r.status != 200 {
        return Err(format!("{url}: HTTP {}", r.status));
    }
    let mut v = Vec::new();
    r.body
        .take(64 << 20)
        .read_to_end(&mut v)
        .map_err(|e| e.to_string())?;
    Ok(v)
}

/// Downloads (or reuses) the file, checks the publisher checksum, unpacks, opens, looks up.
fn check(t: &dyn Transport, cache: &Path, job: Job) -> Result<Entry, String> {
    let mut e = job.entry;
    let id = e.id.clone();
    let file = cache.join(e.urls[0].rsplit('/').next().unwrap_or(&id));
    let (algo, want) = &job.expect;
    let digests = |p: &Path| -> std::io::Result<(String, String, u64)> {
        let mut f = fs::File::open(p)?;
        let (mut a, mut b, mut n) = (Sha256::new(), Sha512::new(), 0u64);
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let k = f.read(&mut buf)?;
            if k == 0 {
                break;
            }
            a.update(&buf[..k]);
            b.update(&buf[..k]);
            n += k as u64;
        }
        Ok((hex(&a.finalize()), hex(&b.finalize()), n))
    };
    let matches = |d: &(String, String, u64)| {
        if *algo == "sha512" {
            d.1 == *want
        } else {
            d.0 == *want
        }
    };
    let mut d = digests(&file).ok().filter(|d| matches(d));
    if d.is_none() {
        let r = t
            .get(&e.urls[0], 0)
            .map_err(|x| format!("{id}: {}", x.message()))?;
        if r.status != 200 {
            return Err(format!("{id}: HTTP {} for {}", r.status, e.urls[0]));
        }
        let tmp = file.with_extension("download");
        let mut out = fs::File::create(&tmp).map_err(|x| x.to_string())?;
        std::io::copy(&mut r.body.take(512 << 20), &mut out).map_err(|x| format!("{id}: {x}"))?;
        out.flush().ok();
        fs::rename(&tmp, &file).map_err(|x| x.to_string())?;
        let got = digests(&file).map_err(|x| x.to_string())?;
        if !matches(&got) {
            return Err(format!("{id}: {algo} mismatch with the publisher's value"));
        }
        d = Some(got);
    }
    let (sha256, _, size) = d.unwrap();
    if e.size != 0 && e.size != size {
        eprintln!(
            "note {id}: publisher size {} differs from the file ({size})",
            e.size
        );
    }
    e.size = size;
    e.sha256 = sha256;

    let work = tempdir(cache, &id);
    let staging = work.join(&id);
    fs::create_dir_all(&staging).map_err(|x| x.to_string())?;
    // Unpack exactly as the device would (size limits from a provisional installed size).
    let mut provisional = e.clone();
    provisional.installed_size = size * 8;
    let un = unpack::unpack(
        e.format,
        &file,
        &staging,
        &id,
        Some(&e.name),
        &unpack_limits(&provisional),
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .map_err(|x| format!("{id}: unpack: {}", x.message()))?;
    let dict = rosie_dict::Dictionary::open(&un.ifo).map_err(|x| format!("{id}: open: {x}"))?;
    e.words = dict.word_count() as u64;
    if job.detect {
        let ifo = fs::read_to_string(&un.ifo).unwrap_or_default();
        e.name = ifo_field(&ifo, "bookname").unwrap_or_else(|| e.name.clone());
        let desc = ifo_field(&ifo, "description").unwrap_or_default();
        let copying = un
            .docs
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .collect::<Vec<_>>()
            .join("\n");
        let (lic, url) = detect_licence(&desc, &copying)
            .ok_or_else(|| format!("{id}: licence not recognised: {}", short(&desc, 300)))?;
        e.licence = job.over.licence.clone().unwrap_or_else(|| lic.into());
        e.licence_url = job.over.licence_url.clone().unwrap_or_else(|| url.into());
        e.attribution = attribution(&desc, &e);
        if let Some(p) = &job.over.attribution_prefix {
            e.attribution = format!("{p} {}", e.attribution);
        }
        e.description = describe(&desc, &e);
        e.sample = pick_sample(&staging.join(format!("{id}.idx")), &dict)
            .ok_or_else(|| format!("{id}: no usable sample word"))?;
    }
    let hits = dict
        .lookup(&e.sample)
        .map_err(|x| format!("{id}: lookup: {x}"))?;
    if hits.is_empty() || hits[0].text.trim().is_empty() {
        return Err(format!("{id}: sample {:?} not found", e.sample));
    }
    drop(dict);
    // The installed size: the unpacked files plus the notes the installer adds.
    let rec = Record {
        id: id.clone(),
        name: e.name.clone(),
        from: e.from.clone(),
        to: e.to.clone(),
        source: e.source.clone(),
        edition: e.edition.clone(),
        licence: e.licence.clone(),
        licence_url: e.licence_url.clone(),
        attribution: e.attribution.clone(),
        homepage: e.homepage.clone(),
        url: e.urls[0].clone(),
        sha256: e.sha256.clone(),
        words: e.words,
        bytes: 0,
        ifo: String::new(),
        sample: e.sample.clone(),
        docs: vec![],
    };
    e.installed_size = dir_size(&staging) + about_text(&rec).len() as u64 + 2048;
    let _ = fs::remove_dir_all(&work);
    Ok(e)
}

fn tempdir(cache: &Path, id: &str) -> PathBuf {
    let p = cache
        .join("work")
        .join(format!("{id}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    p
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn ifo_field(ifo: &str, key: &str) -> Option<String> {
    ifo.lines()
        .find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Licence from the `.ifo` description (FreeDict writes the TEI availability there) or the
/// COPYING file.
fn detect_licence(desc: &str, copying: &str) -> Option<(&'static str, &'static str)> {
    let d = desc.to_lowercase();
    let c = copying.to_lowercase();
    let table: [(&str, &str, &str); 6] = [
        (
            "by-sa/4.0",
            "CC-BY-SA-4.0",
            "https://creativecommons.org/licenses/by-sa/4.0/",
        ),
        (
            "attribution-sharealike 4.0",
            "CC-BY-SA-4.0",
            "https://creativecommons.org/licenses/by-sa/4.0/",
        ),
        (
            "by-sa/3.0",
            "CC-BY-SA-3.0",
            "https://creativecommons.org/licenses/by-sa/3.0/",
        ),
        (
            "attribution-sharealike 3.0",
            "CC-BY-SA-3.0",
            "https://creativecommons.org/licenses/by-sa/3.0/",
        ),
        (
            "by/3.0",
            "CC-BY-3.0",
            "https://creativecommons.org/licenses/by/3.0/",
        ),
        (
            "by/4.0",
            "CC-BY-4.0",
            "https://creativecommons.org/licenses/by/4.0/",
        ),
    ];
    for (k, id, url) in table {
        if d.contains(k) {
            return Some((id, url));
        }
    }
    for s in [&d, &c] {
        if s.contains("general public license") || s.contains("gpl") {
            let v3 = s.contains("version 3")
                || s.contains("gpl-3")
                || s.contains("gplv3")
                || s.contains("gpl 3");
            // Whether later versions are allowed is in the dictionary's own statement (the
            // .ifo description); the licence text in COPYING always mentions "any later
            // version", so it cannot say.
            let later = d.contains("or later")
                || d.contains("any later version")
                || d.contains("or (at your option)");
            return Some(match (v3, later) {
                (true, _) => (
                    "GPL-3.0-or-later",
                    "https://www.gnu.org/licenses/gpl-3.0.html",
                ),
                (false, true) => (
                    "GPL-2.0-or-later",
                    "https://www.gnu.org/licenses/old-licenses/gpl-2.0.html",
                ),
                (false, false) => (
                    "GPL-2.0-only",
                    "https://www.gnu.org/licenses/old-licenses/gpl-2.0.html",
                ),
            });
        }
    }
    if c.contains("creative commons attribution-sharealike") || c.contains("cc-by-sa") {
        return Some((
            "CC-BY-SA-3.0",
            "https://creativecommons.org/licenses/by-sa/3.0/",
        ));
    }
    None
}

fn strip_html(s: &str) -> String {
    rosie_dict::strip_markup(&s.replace("<br>", "\n"))
}

/// Copyright and source lines from the description, plus FreeDict.
fn attribution(desc: &str, e: &Entry) -> String {
    let text = strip_html(desc);
    let mut parts: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| {
            let low = l.to_lowercase();
            low.starts_with("copyright")
                || low.starts_with("©")
                || low.starts_with("(c)")
                || low.contains("edrdg")
                || low.starts_with("publisher")
        })
        .map(|l| short(l, 160))
        .take(4)
        .collect();
    if parts.is_empty() {
        parts.push(format!("{} contributors", e.name));
    }
    parts.push(format!(
        "Distributed by FreeDict (https://freedict.org), edition {}.",
        e.edition
    ));
    parts.join(" ")
}

fn describe(desc: &str, e: &Entry) -> String {
    let wik = desc.contains("WikDict") || desc.to_lowercase().contains("wiktionary");
    let jm = desc.contains("JMdict") || desc.contains("EDRDG");
    let what = if wik {
        "FreeDict + WikDict (from Wiktionary)"
    } else if jm {
        "FreeDict (from JMdict, EDRDG)"
    } else {
        "FreeDict"
    };
    let _ = e;
    what.to_string()
}

/// A headword about a third into the index: letters only, 3..=12 chars, that looks up.
fn pick_sample(idx: &Path, dict: &rosie_dict::Dictionary) -> Option<String> {
    let b = fs::read(idx).ok()?;
    let mut words = Vec::new();
    let mut p = 0;
    while p < b.len() {
        let z = b[p..].iter().position(|&c| c == 0)?;
        words.push(String::from_utf8_lossy(&b[p..p + z]).into_owned());
        p += z + 1 + 8;
    }
    let n = words.len();
    (0..n)
        .map(|i| (i + n / 3) % n)
        .map(|i| &words[i])
        .filter(|w| (3..=12).contains(&w.chars().count()) && w.chars().all(char::is_alphabetic))
        .take(50)
        .find(|w| dict.lookup(w).map(|v| !v.is_empty()).unwrap_or(false))
        .cloned()
}

fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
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

fn report_md(cat: &Catalogue, failed: &[String]) -> String {
    let mut s = format!(
        "# Dictionaries catalogue v{} ({} entries, generated {})\n\n",
        cat.version,
        cat.dictionaries.len(),
        cat.generated
    );
    let total: u64 = cat.dictionaries.iter().map(|d| d.size).sum();
    let inst: u64 = cat.dictionaries.iter().map(|d| d.installed_size).sum();
    s.push_str(&format!(
        "Downloads total {:.1} MB, installed total {:.1} MB.\n\n",
        total as f64 / 1e6,
        inst as f64 / 1e6
    ));
    let mut lic: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &cat.dictionaries {
        *lic.entry(&d.licence).or_default() += 1;
    }
    s.push_str("Licences: ");
    s.push_str(
        &lic.iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", "),
    );
    s.push_str("\n\n| id | languages | words | download | installed | licence | source |\n|---|---|---|---|---|---|---|\n");
    for d in &cat.dictionaries {
        s.push_str(&format!(
            "| {} | {} | {} | {:.1} MB | {:.1} MB | {} | {} {} |\n",
            d.id,
            d.languages(),
            d.words,
            d.size as f64 / 1e6,
            d.installed_size as f64 / 1e6,
            d.licence,
            d.source,
            d.edition
        ));
    }
    if !failed.is_empty() {
        s.push_str("\nFailed:\n");
        for f in failed {
            s.push_str(&format!("- {f}\n"));
        }
    }
    s
}
