//! Release tooling: package, index, sign, verify, keygen.

mod package;

use std::path::PathBuf;
use std::process::ExitCode;

type Result<T> = std::result::Result<T, String>;

const USAGE: &str = "usage:
  xtask package --app <the app's repository> --target <triple> --out <dir>
  xtask index --out <dir> [--last <index.json> --keep <file of ids>]
  xtask sign --key <secret key file> <files...>
  xtask verify --pubkey <pub file> <files...>
  xtask keygen <dir>";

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
    match cmd.as_str() {
        "package" => {
            let app = flag(&flags, "app")?;
            let app = std::fs::canonicalize(&app).map_err(|e| format!("{app}: {e}"))?;
            let p = package::package_app(
                &app,
                &flag(&flags, "target")?,
                &PathBuf::from(flag(&flags, "out")?),
            )?;
            println!("{}", p.display());
        }
        "index" => {
            let out = PathBuf::from(flag(&flags, "out")?);
            let kept = match flag(&flags, "keep") {
                Ok(ids) => package::kept(&PathBuf::from(flag(&flags, "last")?), &PathBuf::from(ids))?,
                Err(_) => Vec::new(),
            };
            let p = package::write_index(&out, kept)?;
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
