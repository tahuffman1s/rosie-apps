//! Parse, validate and serialize keymap.toml (a small TOML subset).

use crate::keymap::*;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "keymap: {}", self.message)
        } else {
            write!(f, "keymap line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub keymap: Keymap,
    /// Ignored content (unknown keys, actions, sections), for the log.
    pub warnings: Vec<String>,
}

enum Value {
    Str(String),
    Int(i64),
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in line.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '#' {
            return &line[..i];
        }
    }
    line
}

fn parse_value(s: &str) -> Result<Value, String> {
    if let Some(rest) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        loop {
            match chars.next() {
                None => return Err("unterminated string".into()),
                Some('"') => break,
                Some('\\') => match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    _ => return Err("unsupported escape in string".into()),
                },
                Some(c) => out.push(c),
            }
        }
        if !chars.as_str().trim().is_empty() {
            return Err("unexpected text after string".into());
        }
        Ok(Value::Str(out))
    } else {
        s.parse::<i64>()
            .map(Value::Int)
            .map_err(|_| format!("expected a \"string\" or a whole number, got `{s}`"))
    }
}

enum Section {
    Top,
    Settings,
    Ctx(Context),
    Unknown,
}

/// Parse and validate. Hard errors: syntax, wrong value types, duplicate keys, bad
/// version, out-of-range settings. Unknown keys/actions/sections are ignored with a
/// warning; missing entries keep their defaults.
pub fn parse(text: &str) -> Result<Parsed, ParseError> {
    let mut km = Keymap::defaults();
    let mut warnings = Vec::new();
    let mut section = Section::Top;
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut version: Option<u32> = None;
    let mut cur = String::new();

    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let err = |m: String| ParseError {
            line: n,
            message: m,
        };
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let name = rest
                .strip_suffix(']')
                .ok_or_else(|| err("section header is missing `]`".into()))?
                .trim();
            cur = name.to_string();
            section = match name {
                "settings" => Section::Settings,
                _ => match Context::from_name(name) {
                    Some(c) => Section::Ctx(c),
                    None => {
                        warnings.push(format!("line {n}: unknown section [{name}] ignored"));
                        Section::Unknown
                    }
                },
            };
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| err(format!("expected `key = value`, got `{line}`")))?;
        let key = k.trim().to_string();
        let value = parse_value(v.trim()).map_err(&err)?;
        let id = (cur.clone(), key.clone());
        if seen.contains(&id) {
            return Err(err(format!("duplicate key `{key}`")));
        }
        seen.push(id);

        match section {
            Section::Top => {
                if key == "version" {
                    match value {
                        Value::Int(v) if v >= 1 => version = Some(v as u32),
                        _ => return Err(err("version must be a whole number >= 1".into())),
                    }
                } else {
                    warnings.push(format!("line {n}: unknown top-level key `{key}` ignored"));
                }
            }
            Section::Unknown => {}
            Section::Settings => {
                let Value::Int(v) = value else {
                    if matches!(key.as_str(), "long_press_ms" | "double_press_ms") {
                        return Err(err(format!("`{key}` must be a whole number")));
                    }
                    warnings.push(format!("line {n}: unknown setting `{key}` ignored"));
                    continue;
                };
                let v32 = u32::try_from(v).map_err(|_| err(format!("`{key}` out of range")))?;
                match key.as_str() {
                    "long_press_ms" => km.set_long_press_ms(v32).map_err(|e| err(e.0))?,
                    "double_press_ms" => km.set_double_press_ms(v32).map_err(|e| err(e.0))?,
                    _ => warnings.push(format!("line {n}: unknown setting `{key}` ignored")),
                }
            }
            Section::Ctx(ctx) => {
                let Some((kname, pname)) = key.split_once('.') else {
                    warnings.push(format!(
                        "line {n}: `{key}` is not of the form <key>.<press>, ignored"
                    ));
                    continue;
                };
                let Some(lk) = LogicalKey::from_name(kname) else {
                    warnings.push(format!("line {n}: unknown key `{kname}` ignored"));
                    continue;
                };
                let Some(pk) = PressKind::from_name(pname) else {
                    warnings.push(format!("line {n}: unknown press kind `{pname}` ignored"));
                    continue;
                };
                let Value::Str(a) = value else {
                    return Err(err(format!("`{key}` needs an action name in quotes")));
                };
                match Action::from_name(&a) {
                    Some(act) => km.set(ctx, lk, pk, act),
                    None => warnings.push(format!(
                        "line {n}: unknown action \"{a}\" for {key} ignored (keeping {})",
                        km.action(ctx, lk, pk)
                    )),
                }
            }
        }
    }

    match version {
        None => {
            return Err(ParseError {
                line: 0,
                message: "missing `version = 1` at the top of the file".into(),
            })
        }
        Some(v) if v > SCHEMA_VERSION => {
            return Err(ParseError {
                line: 0,
                message: format!(
                    "file is schema version {v}, this Rosie understands up to {SCHEMA_VERSION}"
                ),
            })
        }
        _ => {}
    }
    Ok(Parsed {
        keymap: km,
        warnings,
    })
}

/// Stable, commented serialization. Writes every binding explicitly so the file
/// documents itself; `parse(serialize(k)) == k`.
pub fn serialize(km: &Keymap) -> String {
    let mut s = String::new();
    s.push_str("# Rosie button map. Edit by hand or with the Buttons app.\n");
    s.push_str("# Format: docs/keymap.md. Unknown keys and actions are ignored.\n");
    s.push_str(&format!("version = {}\n\n", km.version));
    s.push_str("[settings]\n");
    s.push_str("# Hold time for a long press, in ms (200..3000).\n");
    s.push_str(&format!("long_press_ms = {}\n", km.long_press_ms));
    s.push_str("# Max gap between two presses for a double press, in ms (100..1000); 0 turns\n");
    s.push_str("# double press off. Short presses of keys with a double binding wait this long.\n");
    s.push_str(&format!("double_press_ms = {}\n", km.double_press_ms));
    for ctx in Context::ALL {
        s.push('\n');
        s.push_str(match ctx {
            Context::Reader => "# While reading a book.\n",
            Context::Ui => "# Library, menus and everywhere else.\n",
        });
        s.push_str(&format!("[{}]\n", ctx.name()));
        for key in LogicalKey::ALL {
            let codes: Vec<String> = key.codes().iter().map(|c| c.to_string()).collect();
            s.push_str(&format!("# {} (evdev {})\n", key.name(), codes.join(", ")));
            for kind in PressKind::ALL {
                s.push_str(&format!(
                    "{}.{} = \"{}\"\n",
                    key.name(),
                    kind.name(),
                    km.action(ctx, key, kind).name()
                ));
            }
        }
    }
    s
}

/// Write via a temp file in the same directory, fsync, then rename.
pub fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("keymap.toml");
    let tmp = dir.join(format!(".{name}.tmp"));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

pub fn save(path: &Path, km: &Keymap) -> std::io::Result<()> {
    write_atomic(path, &serialize(km))
}

/// Load a keymap file. A missing file gives defaults; a broken one gives defaults plus
/// the error in `warnings`, so a typo never locks the user out of their buttons.
pub fn load(path: &Path) -> Parsed {
    match fs::read_to_string(path) {
        Ok(t) => match parse(&t) {
            Ok(p) => p,
            Err(e) => Parsed {
                keymap: Keymap::defaults(),
                warnings: vec![format!("{}: {e}; using defaults", path.display())],
            },
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Parsed {
            keymap: Keymap::defaults(),
            warnings: vec![],
        },
        Err(e) => Parsed {
            keymap: Keymap::defaults(),
            warnings: vec![format!("{}: {e}; using defaults", path.display())],
        },
    }
}
