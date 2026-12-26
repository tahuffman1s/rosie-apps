//! Release tooling: package, index, sign, verify, keygen.

mod fonts;
mod package;

use std::path::PathBuf;
use std::process::ExitCode;

type Result<T> = std::result::Result<T, String>;

const USAGE: &str = "usage:
  xtask package --target <triple> --out <dir> [--root <repo> | --app <repo of one app>]
  xtask index --out <dir> --base-url <url>
  xtask sign --key <secret key file> <files...>
  xtask verify --pubkey <pub file> <files...>
  xtask keygen <dir>
  xtask fonts-catalogue [--cache <dir>] [--root <repo>]
  xtask fonts-verify [--cache <dir>] [--root <repo>]";

/// Split args into `--flag value` pairs and positionals.
type Flags = Vec<(String, String)>;

fn parse(args: &[String]) -> Result<(Flags, Vec<String>)> {
    let (mut flags, mut pos) = (Vec::new(), Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(f) = a.strip_prefix("--") {
            let v = it.next().ok_or(format!("--{f} needs a value"))?;
            flags.push((f.to_string(), v.clone()));
        } else {
            pos.push(a.clone());
        }
    }
    Ok((flags, pos))
}

fn flag(flags: &[(String, String)], name: &str) -> Result<String> {
    flags
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
        .ok_or(format!("missing --{name}\n{USAGE}"))
}

fn run(args: Vec<String>) -> Result<()> {
    let cmd = args.first().ok_or(USAGE.to_string())?.clone();
    let (flags, pos) = parse(&args[1..])?;
    let root = flags
        .iter()
        .find(|(k, _)| k == "root")
        .map(|(_, v)| PathBuf::from(v))
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".."));
    match cmd.as_str() {
        "package" => {
            let target = flag(&flags, "target")?;
            let to = PathBuf::from(flag(&flags, "out")?);
            // An app in a repository of its own: app.toml and target/ at the top.
            let out = match flag(&flags, "app") {
                Ok(app) => {
                    let app = std::fs::canonicalize(&app).map_err(|e| format!("{app}: {e}"))?;
                    vec![package::package_app(&app, &app, &target, &to)?]
                }
                Err(_) => package::package_all(&root, &target, &to)?,
            };
            for p in out {
                println!("{}", p.display());
            }
        }
        "index" => {
            let p = package::write_index(
                &PathBuf::from(flag(&flags, "out")?),
                &flag(&flags, "base-url")?,
            )?;
            println!("{}", p.display());
        }
        "sign" => {
            let key = PathBuf::from(flag(&flags, "key")?);
            if pos.is_empty() {
                return Err("no files to sign".into());
            }
            for f in pos {
                println!("{}", package::sign(&key, &PathBuf::from(f))?.display());
            }
        }
        "verify" => {
            let pk = std::fs::read_to_string(flag(&flags, "pubkey")?).map_err(|e| e.to_string())?;
            if pos.is_empty() {
                return Err("no files to verify".into());
            }
            for f in pos {
                let f = PathBuf::from(f);
                package::verify(&f, &pk)?;
                println!("ok {}", f.display());
            }
        }
        "keygen" => {
            let d = pos.first().ok_or(USAGE.to_string())?;
            let (p, s) = rosie_update::keygen(&PathBuf::from(d)).map_err(|e| e.to_string())?;
            println!("{}\n{}", p.display(), s.display());
        }
        "fonts-catalogue" => fonts::catalogue(&root, &fonts::cache_dir(&root, &flags))?,
        "fonts-verify" => fonts::verify(&root, &fonts::cache_dir(&root, &flags))?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
