//! Package apps into <id>-<version>.tar.gz and build index.json, using Rosie's store format.

use crate::Result;
use base64::Engine;
use rosie_app::store::{self, Index, IndexEntry};
use rosie_app::Manifest;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn e<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Crate version from Cargo.toml.
fn crate_version(dir: &Path) -> Result<String> {
    let p = dir.join("Cargo.toml");
    let t: toml::Table = fs::read_to_string(&p)
        .map_err(|x| format!("{}: {x}", p.display()))?
        .parse()
        .map_err(e)?;
    t.get("package")
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .map(String::from)
        .ok_or(format!("{}: no package.version", p.display()))
}

/// The package of the app in `dir`, a repository with app.toml and target/ at the top;
/// returns its path.
pub fn package_app(dir: &Path, target: &str, out: &Path) -> Result<PathBuf> {
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let mf = Manifest::load(dir).map_err(|x| format!("{name}/app.toml: {x}"))?;
    // An app that is not a crate (NetSurf, KOReader) has only app.toml; Chromium's version is
    // not that of the crate around it, and its Cargo.toml names only a workspace.
    let crate_toml = fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
    if crate_toml.lines().any(|l| l.trim() == "[package]") {
        let cv = crate_version(dir)?;
        if cv != mf.version {
            return Err(format!(
                "{name}: app.toml version {} != crate version {cv}",
                mf.version
            ));
        }
    }
    let icon_rel = mf.icon.clone().unwrap_or_else(|| "icon.png".into());
    let icon = dir.join(&icon_rel);
    if !icon.is_file() {
        return Err(format!("{name}: missing icon {}", icon.display()));
    }
    let bin_name = Path::new(&mf.exec)
        .file_name()
        .ok_or(format!("{name}: bad exec"))?;
    let bin = dir
        .join("target")
        .join(target)
        .join("release")
        .join(bin_name);
    if !bin.is_file() {
        return Err(format!(
            "{name}: release binary not found: {}",
            bin.display()
        ));
    }
    fs::create_dir_all(out).map_err(e)?;
    let stage = out.join(format!(".stage-{}", mf.id));
    let _ = fs::remove_dir_all(&stage);
    let exec_dst = stage.join(&mf.exec);
    fs::create_dir_all(exec_dst.parent().unwrap()).map_err(e)?;
    fs::copy(dir.join("app.toml"), stage.join("app.toml")).map_err(e)?;
    if let Some(p) = icon_rel.rfind('/') {
        fs::create_dir_all(stage.join(&icon_rel[..p])).map_err(e)?;
    }
    fs::copy(&icon, stage.join(&icon_rel)).map_err(e)?;
    fs::copy(&bin, &exec_dst).map_err(e)?;
    // What else the app's build left for its package: <binary>.files/ beside the binary.
    let extra = bin.with_file_name(format!("{}.files", bin_name.to_string_lossy()));
    if extra.is_dir() {
        copy_tree(&extra, &stage)?;
    }
    let path = out.join(format!("{}-{}.tar.gz", mf.id, mf.version));
    let r = store::pack(&stage, &path).map_err(e);
    let _ = fs::remove_dir_all(&stage);
    r?;
    Ok(path)
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(e)?;
    for ent in fs::read_dir(from).map_err(|x| format!("{}: {x}", from.display()))? {
        let ent = ent.map_err(e)?;
        let dst = to.join(ent.file_name());
        if ent.path().is_dir() {
            copy_tree(&ent.path(), &dst)?;
        } else {
            fs::copy(ent.path(), &dst).map_err(|x| format!("{}: {x}", ent.path().display()))?;
        }
    }
    Ok(())
}

fn rfc3339_utc(secs: u64) -> String {
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// app.toml text and icon bytes from a package.
fn read_package(pkg: &Path) -> Result<(Manifest, Option<Vec<u8>>)> {
    let gz = flate2::read::GzDecoder::new(fs::File::open(pkg).map_err(e)?);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for ent in tar::Archive::new(gz).entries().map_err(e)? {
        let mut ent = ent.map_err(e)?;
        let n = ent.path().map_err(e)?.to_string_lossy().into_owned();
        let mut b = Vec::new();
        ent.read_to_end(&mut b).map_err(e)?;
        files.push((n, b));
    }
    let find = |n: &str| files.iter().find(|(f, _)| f == n).map(|(_, b)| b.clone());
    let text = String::from_utf8(
        find("app.toml").ok_or(format!("{}: no app.toml inside", pkg.display()))?,
    )
    .map_err(e)?;
    let mf = Manifest::parse(&text).map_err(e)?;
    let icon = mf.icon.as_deref().and_then(find);
    Ok((mf, icon))
}

/// Rasterise an SVG to a `size`x`size` greyscale PNG on a white background.
fn rasterise_svg(svg: &[u8], size: u32) -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default())
        .map_err(|x| format!("icon svg: {x}"))?;
    let mut pm = tiny_skia::Pixmap::new(size, size).ok_or("icon svg: bad size")?;
    pm.fill(tiny_skia::Color::WHITE);
    let ts = tiny_skia::Transform::from_scale(
        size as f32 / tree.size().width(),
        size as f32 / tree.size().height(),
    );
    resvg::render(&tree, ts, &mut pm.as_mut());
    // Opaque after the white fill, so premultiplied == straight.
    let luma: Vec<u8> = pm
        .data()
        .chunks_exact(4)
        .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
        .collect();
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, size, size);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .map_err(e)?
        .write_image_data(&luma)
        .map_err(e)?;
    Ok(out)
}

pub fn build_index(dir: &Path, now: u64) -> Result<Index> {
    let mut pkgs: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(e)?
        .filter_map(|d| d.ok().map(|d| d.path()))
        .filter(|p| p.to_string_lossy().ends_with(".tar.gz"))
        .collect();
    pkgs.sort();
    let mut apps = Vec::new();
    for p in pkgs {
        let (mf, icon) = read_package(&p)?;
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let is_svg = mf
            .icon
            .as_deref()
            .is_some_and(|i| i.to_ascii_lowercase().ends_with(".svg"));
        let (icon_png, icon_svg) = match icon {
            Some(i) if is_svg => (Some(b64(&rasterise_svg(&i, 128)?)), Some(b64(&i))),
            Some(i) => (Some(b64(&i)), None),
            None => (None, None),
        };
        let bytes = fs::read(&p).map_err(e)?;
        let file = p.file_name().unwrap().to_string_lossy().into_owned();
        let u = p.with_file_name(format!("{file}.url"));
        let url = fs::read_to_string(&u).map_err(|x| format!("{}: {x}", u.display()))?;
        let url = url.trim().to_string();
        let permissions = mf
            .permissions
            .iter()
            .map(|x| {
                serde_json::to_value(x)
                    .map_err(e)
                    .map(|v| v.as_str().unwrap_or("unknown").to_string())
            })
            .collect::<Result<Vec<_>>>()?;
        apps.push(IndexEntry {
            id: mf.id,
            name: mf.name,
            version: mf.version,
            description: mf.description,
            author: mf.author,
            min_rosie: mf.min_rosie,
            permissions,
            url,
            sha256: store::sha256_hex(&bytes),
            size: bytes.len() as u64,
            icon_png,
            icon_svg,
        });
    }
    Ok(Index {
        format: store::INDEX_FORMAT,
        generated: rfc3339_utc(now),
        apps,
    })
}

/// The entries of `last`, the store's index until now, for the ids in the file `ids`: apps that
/// stay as they are. They are signed again, so the caller has verified `last`.
pub fn kept(last: &Path, ids: &Path) -> Result<Vec<IndexEntry>> {
    let idx: Index = serde_json::from_slice(&fs::read(last).map_err(e)?)
        .map_err(|x| format!("{}: {x}", last.display()))?;
    fs::read_to_string(ids)
        .map_err(|x| format!("{}: {x}", ids.display()))?
        .split_whitespace()
        .map(|id| {
            let found = idx.apps.iter().find(|a| a.id == id);
            found.cloned().ok_or(format!("{id} is not in {}", last.display()))
        })
        .collect()
}

/// index.json of the packages in `dir`, each with a `<package>.url` that says where it is
/// (store/fetch.sh), and of the entries `kept`.
pub fn write_index(dir: &Path, kept: Vec<IndexEntry>) -> Result<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(e)?
        .as_secs();
    let mut idx = build_index(dir, now)?;
    for k in kept {
        if idx.apps.iter().any(|a| a.id == k.id) {
            return Err(format!("{}: kept, and there is a package of it", k.id));
        }
        idx.apps.push(k);
    }
    idx.apps.sort_by(|a, b| a.id.cmp(&b.id));
    let path = dir.join("index.json");
    fs::write(&path, serde_json::to_string_pretty(&idx).map_err(e)? + "\n").map_err(e)?;
    Ok(path)
}

pub fn sign(key: &Path, file: &Path) -> Result<PathBuf> {
    rosie_update::sign_file(key, file).map_err(e)
}

fn sig_path(f: &Path) -> PathBuf {
    let mut s = f.as_os_str().to_owned();
    s.push(".minisig");
    PathBuf::from(s)
}

/// Verify `file` against `<file>.minisig`; index.json goes through Rosie's own index check.
pub fn verify(file: &Path, pubkey: &str) -> Result<()> {
    let sig = sig_path(file);
    if file.file_name().is_some_and(|n| n == "index.json") {
        let json = fs::read(file).map_err(e)?;
        store::verify_index(&json, &fs::read_to_string(&sig).map_err(e)?, pubkey)
            .map(|_| ())
            .map_err(e)
    } else {
        rosie_update::verify_file(file, &sig, pubkey).map_err(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = "id=\"eros.demo\"\nname=\"Demo\"\nversion=\"1.2.3\"\nexec=\"bin/demo\"\nicon=\"icon.png\"\nmin_rosie=\"0.1.0\"\ndescription=\"d\"\nauthor=\"me\"\npermissions=[\"wifi\"]\n";

    fn fixture(root: &Path) {
        let app = root;
        fs::write(
            app.join("Cargo.toml"),
            "[package]\nname=\"rosie-demo\"\nversion=\"1.2.3\"\n",
        )
        .unwrap();
        fs::write(app.join("app.toml"), TOML).unwrap();
        fs::write(app.join("icon.png"), b"png").unwrap();
        let rel = root.join("target/t/release");
        fs::create_dir_all(&rel).unwrap();
        fs::write(rel.join("demo"), b"ELF").unwrap();
    }

    fn packed(root: &Path, out: &Path) -> PathBuf {
        let p = package_app(root, "t", out).unwrap();
        fs::write(out.join("eros.demo-1.2.3.tar.gz.url"), "https://x.test/p").unwrap();
        p
    }

    #[test]
    fn package_index_sign_install() {
        let d = tempfile::tempdir().unwrap();
        fixture(d.path());
        let out = d.path().join("dist");
        let pkgs = [package_app(d.path(), "t", &out).unwrap()];
        assert_eq!(pkgs, [out.join("eros.demo-1.2.3.tar.gz")]);
        assert!(fs::read_dir(&out).unwrap().all(|f| !f
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".stage")));

        // Without its .url a package has no place in the index.
        assert!(write_index(&out, vec![]).unwrap_err().contains(".url"));
        fs::write(
            out.join("eros.demo-1.2.3.tar.gz.url"),
            "https://x.test/dl/eros.demo-1.2.3.tar.gz\n",
        )
        .unwrap();
        let ip = write_index(&out, vec![]).unwrap();
        let json = fs::read(&ip).unwrap();
        let idx: Index = serde_json::from_slice(&json).unwrap();
        assert_eq!(idx.format, 1);
        assert_eq!(idx.apps[0].url, "https://x.test/dl/eros.demo-1.2.3.tar.gz");
        assert!(idx.generated.ends_with('Z'));
        let a = &idx.apps[0];
        assert_eq!(
            (a.id.as_str(), a.version.as_str(), a.author.as_str()),
            ("eros.demo", "1.2.3", "me")
        );
        assert_eq!(a.permissions, vec!["wifi"]);
        assert_eq!(a.url, "https://x.test/dl/eros.demo-1.2.3.tar.gz");
        assert_eq!(a.icon_bytes().unwrap(), b"png");
        assert!(a.icon_svg.is_none());
        assert_eq!(a.size, fs::metadata(&pkgs[0]).unwrap().len());

        // sign, verify (index via Rosie's verify_index), tamper
        let (pk, sk) = rosie_update::keygen(&d.path().join("k")).unwrap();
        let pk_text = fs::read_to_string(pk).unwrap();
        sign(&sk, &ip).unwrap();
        sign(&sk, &pkgs[0]).unwrap();
        verify(&ip, &pk_text).unwrap();
        verify(&pkgs[0], &pk_text).unwrap();
        fs::write(&pkgs[0], b"tampered").unwrap();
        assert!(verify(&pkgs[0], &pk_text).is_err());
        fs::write(&ip, [json.clone(), b" ".to_vec()].concat()).unwrap();
        assert!(verify(&ip, &pk_text).is_err());
    }

    #[test]
    fn an_app_can_stay_as_it_was() {
        let d = tempfile::tempdir().unwrap();
        fixture(d.path());
        let out = d.path().join("dist");
        packed(d.path(), &out);
        let mut last = build_index(&out, 0).unwrap();
        let demo = last.apps[0].clone();
        for (id, version) in [("eros.aaa", "4.5.6"), ("eros.zzz", "7.8.9")] {
            last.apps.push(IndexEntry {
                id: id.into(),
                version: version.into(),
                ..demo.clone()
            });
        }
        let (lp, ids) = (d.path().join("last.json"), d.path().join("keep"));
        fs::write(&lp, serde_json::to_vec(&last).unwrap()).unwrap();

        // Only what is asked for, whole, and in its place.
        fs::write(&ids, "eros.aaa\n").unwrap();
        let k = kept(&lp, &ids).unwrap();
        assert_eq!(k, [last.apps[1].clone()]);
        let p = write_index(&out, k).unwrap();
        let idx: Index = serde_json::from_slice(&fs::read(p).unwrap()).unwrap();
        assert_eq!(idx.apps, [last.apps[1].clone(), demo]);

        fs::write(&ids, "").unwrap();
        assert!(kept(&lp, &ids).unwrap().is_empty());
        fs::write(&ids, "eros.nobody\n").unwrap();
        assert!(kept(&lp, &ids).unwrap_err().contains("eros.nobody"));
        fs::write(&ids, "eros.demo\n").unwrap();
        assert!(write_index(&out, kept(&lp, &ids).unwrap()).is_err());
    }

    #[test]
    fn svg_icon_gives_svg_and_greyscale_png() {
        const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 96 96\"><rect width=\"96\" height=\"96\" fill=\"black\"/></svg>";
        let d = tempfile::tempdir().unwrap();
        fixture(d.path());
        let app = d.path();
        fs::remove_file(app.join("icon.png")).unwrap();
        fs::write(app.join("icon.svg"), SVG).unwrap();
        fs::write(app.join("app.toml"), TOML.replace("icon.png", "icon.svg")).unwrap();
        let out = d.path().join("dist");
        packed(d.path(), &out);
        let idx = build_index(&out, 0).unwrap();
        let a = &idx.apps[0];
        let b64 = base64::engine::general_purpose::STANDARD;
        assert_eq!(
            base64::Engine::decode(&b64, a.icon_svg.as_ref().unwrap()).unwrap(),
            SVG.as_bytes()
        );
        let dec = png::Decoder::new(std::io::Cursor::new(a.icon_bytes().unwrap()));
        let mut rd = dec.read_info().unwrap();
        let mut buf = vec![0; rd.output_buffer_size().unwrap()];
        let info = rd.next_frame(&mut buf).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (128, 128, png::ColorType::Grayscale)
        );
        assert!(buf[..128 * 128].iter().all(|&v| v == 0));
    }

    #[test]
    fn rosie_installs_our_package() {
        let d = tempfile::tempdir().unwrap();
        fixture(d.path());
        let out = d.path().join("dist");
        let pkgs = [packed(d.path(), &out)];
        let idx = build_index(&out, 0).unwrap();
        let (apps, data) = (d.path().join("apps-root"), d.path().join("data"));
        let m = store::install(
            &idx.apps[0],
            &fs::read(&pkgs[0]).unwrap(),
            &apps,
            &data,
            "0.1.0",
        )
        .unwrap();
        assert_eq!(m.id, "eros.demo");
        assert_eq!(fs::read(apps.join("eros.demo/bin/demo")).unwrap(), b"ELF");
        assert!(apps.join("eros.demo/icon.png").is_file());
        assert_eq!(store::installed(&apps).len(), 1);
    }

    /// apps/netsurf: no crate, and files its build left beside the binary.
    #[test]
    fn an_app_without_a_crate_takes_its_extra_files_along() {
        let d = tempfile::tempdir().unwrap();
        fixture(d.path());
        fs::remove_file(d.path().join("Cargo.toml")).unwrap();
        let extra = d.path().join("target/t/release/demo.files/res/fonts");
        fs::create_dir_all(&extra).unwrap();
        fs::write(extra.join("a.ttf"), b"font").unwrap();
        fs::write(
            d.path().join("target/t/release/demo.files/res/Choices"),
            b"x:1\n",
        )
        .unwrap();
        let out = d.path().join("dist");
        let pkgs = [package_app(d.path(), "t", &out).unwrap()];
        assert_eq!(pkgs, [out.join("eros.demo-1.2.3.tar.gz")]);
        let gz = flate2::read::GzDecoder::new(fs::File::open(&pkgs[0]).unwrap());
        let mut names: Vec<String> = tar::Archive::new(gz)
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "app.toml",
                "bin/demo",
                "icon.png",
                "res/Choices",
                "res/fonts/a.ttf"
            ]
        );
    }

    #[test]
    fn version_mismatch_and_missing_icon() {
        let d = tempfile::tempdir().unwrap();
        fixture(d.path());
        let out = d.path().join("dist");
        fs::remove_file(d.path().join("icon.png")).unwrap();
        assert!(package_app(d.path(), "t", &out)
            .unwrap_err()
            .contains("missing icon"));
        fs::write(d.path().join("icon.png"), b"p").unwrap();
        fs::write(
            d.path().join("Cargo.toml"),
            "[package]\nname=\"x\"\nversion=\"9.9.9\"\n",
        )
        .unwrap();
        assert!(package_app(d.path(), "t", &out)
            .unwrap_err()
            .contains("!= crate version"));
    }

    #[test]
    fn rfc3339() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(1_781_000_000), "2026-06-09T10:13:20Z");
    }
}
