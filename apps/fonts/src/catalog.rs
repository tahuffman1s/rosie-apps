//! The font catalogue: types, parsing and validation.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_FILE_SIZE: u64 = 64 * 1024 * 1024;

/// Families Rosie already bundles; the catalogue must not list them.
const BUNDLED: [&str; 4] = ["Literata", "Bitter", "Noto Serif", "Atkinson Hyperlegible"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Serif,
    Sans,
    Slab,
    Mono,
    Accessible,
    World,
}

impl Category {
    pub const ALL: [Category; 6] = [
        Category::Serif,
        Category::Sans,
        Category::Slab,
        Category::Mono,
        Category::Accessible,
        Category::World,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Serif => "Serif",
            Category::Sans => "Sans",
            Category::Slab => "Slab",
            Category::Mono => "Mono",
            Category::Accessible => "Accessible",
            Category::World => "World",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Face {
    #[serde(rename = "regular")]
    Regular,
    #[serde(rename = "medium")]
    Medium,
    #[serde(rename = "bold")]
    Bold,
    #[serde(rename = "italic")]
    Italic,
    #[serde(rename = "bold-italic")]
    BoldItalic,
}

impl Face {
    /// The file name suffix (`Lora-<suffix>.ttf`).
    pub fn suffix(self) -> &'static str {
        match self {
            Face::Regular => "Regular",
            Face::Medium => "SemiBold",
            Face::Bold => "Bold",
            Face::Italic => "Italic",
            Face::BoldItalic => "BoldItalic",
        }
    }

    pub fn slot(self) -> Slot {
        match self {
            Face::Regular => Slot::Regular,
            Face::Medium => Slot::Medium,
            Face::Bold => Slot::Bold,
            Face::Italic => Slot::Italic,
            Face::BoldItalic => Slot::BoldItalic,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontFile {
    pub face: Face,
    pub file: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenceFile {
    pub file: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Family {
    pub id: String,
    pub name: String,
    pub category: Category,
    #[serde(default)]
    pub scripts: Vec<String>,
    #[serde(default)]
    pub designer: String,
    #[serde(default)]
    pub description: String,
    pub licence: String,
    #[serde(default)]
    pub homepage: String,
    pub licence_file: LicenceFile,
    pub files: Vec<FontFile>,
    /// A line of text in the family's script, for previews and the detail page (Latin families have none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    /// Base64 PNG, optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

impl Family {
    /// Bytes to download: every font file plus the licence.
    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum::<u64>() + self.licence_file.size
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Catalogue {
    pub format: u32,
    pub version: u64,
    pub generated: String,
    pub families: Vec<Family>,
    /// Families dropped by validation, with the reason.
    #[serde(skip)]
    pub rejected: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    Json(String),
    Format(u32),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CatalogError::Json(e) => write!(f, "bad catalogue: {e}"),
            CatalogError::Format(n) => write!(f, "unsupported catalogue format {n}"),
        }
    }
}

impl std::error::Error for CatalogError {}

#[derive(Deserialize)]
struct Raw {
    format: u32,
    #[serde(default)]
    version: u64,
    #[serde(default)]
    generated: String,
    families: Vec<serde_json::Value>,
}

// ---- Rosie's file-name parsing -------------------------------------------------------------

/// Which slot of a family a font file fills (same as Rosie's `typo::fonts::Slot`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Regular,
    Medium,
    Bold,
    Italic,
    BoldItalic,
}

/// Copied from Rosie (`rosie/app/src/typo/fonts.rs`, `parse_name`): splits a font file name
/// (no extension) into a family name and the face it holds. Keep in sync with Rosie.
pub fn parse_name(stem: &str) -> (String, Slot) {
    let norm = stem.replace('_', "-");
    let mut toks: Vec<&str> = norm.split(['-', ' ']).filter(|t| !t.is_empty()).collect();
    let (mut bold, mut italic, mut medium) = (false, false, false);
    while toks.len() > 1 {
        let t = toks[toks.len() - 1].to_ascii_lowercase();
        match t.as_str() {
            "regular" | "normal" | "roman" | "book" => {}
            "bold" | "bd" => bold = true,
            "italic" | "it" | "ital" | "oblique" | "obl" => italic = true,
            "bolditalic" | "boldoblique" | "bi" | "bdit" => {
                bold = true;
                italic = true
            }
            "medium" | "semibold" | "demibold" | "demi" => medium = true,
            _ => break,
        }
        toks.pop();
    }
    let name = if toks.is_empty() {
        stem.replace('_', " ")
    } else {
        toks.join(" ")
    };
    let slot = match (bold, italic, medium) {
        (true, true, _) => Slot::BoldItalic,
        (true, false, _) => Slot::Bold,
        (false, true, _) => Slot::Italic,
        (false, false, true) => Slot::Medium,
        _ => Slot::Regular,
    };
    (name, slot)
}

// ---- validation ----------------------------------------------------------------------------

fn plain_file_name(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with('.')
        && !n.contains("..")
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
}

fn check_remote(what: &str, url: &str, sha: &str, size: u64) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err(format!("{what}: url is not https"));
    }
    if sha.len() != 64
        || !sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(format!("{what}: bad sha256"));
    }
    if size == 0 || size > MAX_FILE_SIZE {
        return Err(format!("{what}: size out of range"));
    }
    Ok(())
}

fn validate(f: &Family) -> Result<(), String> {
    if f.id.is_empty()
        || !f
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("bad id".into());
    }
    if f.name.trim().is_empty() {
        return Err("empty name".into());
    }
    if BUNDLED.iter().any(|b| b.eq_ignore_ascii_case(&f.name)) {
        return Err("family is already bundled with Rosie".into());
    }
    let mut faces = HashSet::new();
    let mut names = HashSet::new();
    let mut prefix: Option<String> = None;
    for ff in &f.files {
        if !plain_file_name(&ff.file) {
            return Err(format!("{}: not a plain file name", ff.file));
        }
        if !faces.insert(ff.face) {
            return Err(format!("duplicate face {}", ff.face.suffix()));
        }
        if !names.insert(ff.file.to_ascii_lowercase()) {
            return Err(format!("{}: duplicate file name", ff.file));
        }
        let (stem, ext) = ff
            .file
            .rsplit_once('.')
            .ok_or_else(|| format!("{}: no extension", ff.file))?;
        if ext != "ttf" && ext != "otf" {
            return Err(format!("{}: not a .ttf or .otf", ff.file));
        }
        let want = format!("-{}", ff.face.suffix());
        let Some(pre) = stem.strip_suffix(&want) else {
            return Err(format!("{}: expected <name>{want}.{ext}", ff.file));
        };
        let (name, slot) = parse_name(stem);
        if slot != ff.face.slot() || name != f.name {
            return Err(format!(
                "{}: Rosie would read this as \"{name}\" {slot:?}",
                ff.file
            ));
        }
        prefix.get_or_insert_with(|| pre.to_string());
        check_remote(&ff.file, &ff.url, &ff.sha256, ff.size)?;
    }
    if !faces.contains(&Face::Regular) {
        return Err("no regular face".into());
    }
    let lf = &f.licence_file;
    if !plain_file_name(&lf.file) {
        return Err(format!("{}: not a plain file name", lf.file));
    }
    let lpre = lf
        .file
        .strip_suffix("-LICENSE.txt")
        .ok_or_else(|| format!("{}: expected <name>-LICENSE.txt", lf.file))?;
    if lpre.replace(['-', '_'], " ").trim() != f.name {
        return Err(format!("{}: licence name does not match family", lf.file));
    }
    if names.contains(&lf.file.to_ascii_lowercase()) {
        return Err("licence file name clashes with a font".into());
    }
    check_remote(&lf.file, &lf.url, &lf.sha256, lf.size)?;
    Ok(())
}

/// Parse and validate. A broken document is an error; a bad family is dropped and listed in
/// `rejected`, so a newer list can add categories and faces an older app does not know.
pub fn parse(bytes: &[u8]) -> Result<Catalogue, CatalogError> {
    let raw: Raw = serde_json::from_slice(bytes).map_err(|e| CatalogError::Json(e.to_string()))?;
    if raw.format != 1 {
        return Err(CatalogError::Format(raw.format));
    }
    let mut out = Catalogue {
        format: 1,
        version: raw.version,
        generated: raw.generated,
        families: vec![],
        rejected: vec![],
    };
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for v in raw.families {
        let label = v
            .get("id")
            .and_then(|i| i.as_str())
            .unwrap_or("?")
            .to_string();
        let fam: Family = match serde_json::from_value(v) {
            Ok(f) => f,
            Err(e) => {
                out.rejected.push(format!("{label}: {e}"));
                continue;
            }
        };
        if let Err(why) = validate(&fam) {
            out.rejected.push(format!("{label}: {why}"));
            continue;
        }
        if !ids.insert(fam.id.clone()) {
            out.rejected.push(format!("{label}: duplicate id"));
            continue;
        }
        if !names.insert(fam.name.to_lowercase()) {
            out.rejected.push(format!("{label}: duplicate family name"));
            continue;
        }
        out.families.push(fam);
    }
    Ok(out)
}

/// The catalogue compiled into the app.
pub fn builtin() -> Catalogue {
    parse(include_bytes!("../catalogue.json")).unwrap_or(Catalogue {
        format: 1,
        version: 0,
        generated: String::new(),
        families: vec![],
        rejected: vec!["builtin catalogue is broken".into()],
    })
}

/// The newer of the built-in and the cached catalogue.
pub fn pick(builtin: Catalogue, cached: Option<Catalogue>) -> Catalogue {
    match cached {
        Some(c) if c.version > builtin.version => c,
        _ => builtin,
    }
}

impl Catalogue {
    pub fn family(&self, id: &str) -> Option<&Family> {
        self.families.iter().find(|f| f.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    pub fn fam(id: &str, name: &str) -> Value {
        json!({"id":id,"name":name,"category":"serif","scripts":["latin"],"designer":"D","description":"d",
          "licence":"OFL-1.1","homepage":"https://x.org",
          "licence_file":{"file":format!("{name}-LICENSE.txt"),"url":"https://x.org/l","sha256":H,"size":100},
          "files":[
            {"face":"regular","file":format!("{name}-Regular.ttf"),"url":"https://x.org/r","sha256":H,"size":1000},
            {"face":"bold-italic","file":format!("{name}-BoldItalic.ttf"),"url":"https://x.org/bi","sha256":H,"size":2000}]})
    }

    fn doc(families: Vec<Value>) -> Vec<u8> {
        serde_json::to_vec(&json!({"format":1,"version":3,"generated":"2026-12-10T12:00:00Z","families":families,"extra":1})).unwrap()
    }

    fn rejected_with(f: Value) -> String {
        let c = parse(&doc(vec![f])).unwrap();
        assert!(c.families.is_empty(), "should be dropped");
        assert_eq!(c.rejected.len(), 1);
        c.rejected[0].clone()
    }

    #[test]
    fn valid_fixture() {
        let c = parse(&doc(vec![
            fam("lora", "Lora"),
            fam("fira-mono", "Fira Mono"),
        ]))
        .unwrap();
        assert_eq!(c.version, 3);
        assert_eq!(c.families.len(), 2);
        assert!(c.rejected.is_empty());
        assert_eq!(c.families[0].total_size(), 3100);
        assert_eq!(c.families[0].files[1].face, Face::BoldItalic);
        assert_eq!(Category::Serif.label(), "Serif");
    }

    #[test]
    fn broken_json_and_format_error() {
        assert!(matches!(parse(b"{nope"), Err(CatalogError::Json(_))));
        assert!(matches!(
            parse(br#"{"format":2,"families":[]}"#),
            Err(CatalogError::Format(2))
        ));
        assert!(matches!(
            parse(br#"{"format":1}"#),
            Err(CatalogError::Json(_))
        ));
    }

    #[test]
    fn unknown_category_and_face_drop_only_that_family() {
        let mut a = fam("a", "Alpha");
        a["category"] = json!("blackletter");
        let mut b = fam("b", "Beta");
        b["files"][0]["face"] = json!("thin");
        let c = parse(&doc(vec![a, b, fam("c", "Gamma")])).unwrap();
        assert_eq!(c.families.len(), 1);
        assert_eq!(c.families[0].id, "c");
        assert_eq!(c.rejected.len(), 2);
    }

    #[test]
    fn each_rule_drops_with_reason() {
        let mut f = fam("Bad_Id", "Lora");
        assert!(rejected_with(f.clone()).contains("bad id"));
        f = fam("lora", "Lora");
        f["files"][0]["file"] = json!("../Lora-Regular.ttf");
        assert!(rejected_with(f).contains("plain file name"));
        f = fam("lora", "Lora");
        f["files"][0]["file"] = json!(".Lora-Regular.ttf");
        assert!(rejected_with(f).contains("plain file name"));
        f = fam("lora", "Lora");
        f["files"][0]["file"] = json!("sub/Lora-Regular.ttf");
        assert!(rejected_with(f).contains("plain file name"));
        f = fam("lora", "Lora");
        f["files"][0]["file"] = json!("Lora-Bold.ttf");
        assert!(rejected_with(f).contains("expected"));
        f = fam("lora", "Lora");
        f["files"][0]["file"] = json!("Other-Regular.ttf");
        assert!(rejected_with(f).contains("Rosie would read"));
        f = fam("lora", "Lora");
        f["files"][0]["file"] = json!("Lora-Regular.woff");
        assert!(rejected_with(f).contains(".ttf or .otf"));
        f = fam("lora", "Lora");
        f["licence_file"]["file"] = json!("COPYING.txt");
        assert!(rejected_with(f).contains("LICENSE.txt"));
        f = fam("lora", "Lora");
        f["files"][1]["url"] = json!("http://x.org/a");
        assert!(rejected_with(f).contains("https"));
        f = fam("lora", "Lora");
        f["files"][1]["sha256"] = json!("ABCDEF");
        assert!(rejected_with(f).contains("sha256"));
        f = fam("lora", "Lora");
        f["files"][1]["sha256"] = json!(H.to_uppercase());
        assert!(rejected_with(f).contains("sha256"));
        f = fam("lora", "Lora");
        f["files"][1]["size"] = json!(0);
        assert!(rejected_with(f).contains("size"));
        f = fam("lora", "Lora");
        f["files"][1]["size"] = json!(MAX_FILE_SIZE + 1);
        assert!(rejected_with(f).contains("size"));
        f = fam("lora", "Lora");
        f["files"].as_array_mut().unwrap().remove(0);
        assert!(rejected_with(f).contains("no regular"));
        f = fam("lora", "Lora");
        let dup = f["files"][0].clone();
        f["files"].as_array_mut().unwrap().push(dup);
        assert!(rejected_with(f).contains("duplicate face"));
    }

    #[test]
    fn bundled_families_refused_and_duplicates_dropped() {
        for n in ["Literata", "bitter", "Noto Serif", "ATKINSON HYPERLEGIBLE"] {
            assert!(rejected_with(fam("x", n)).contains("bundled"), "{n}");
        }
        let c = parse(&doc(vec![
            fam("lora", "Lora"),
            fam("lora", "Lora2"),
            fam("other", "Lora"),
        ]))
        .unwrap();
        assert_eq!(c.families.len(), 1);
        assert_eq!(c.rejected.len(), 2);
    }

    #[test]
    fn pick_by_version() {
        let mut a = parse(&doc(vec![])).unwrap();
        a.version = 5;
        let mut b = a.clone();
        b.version = 6;
        assert_eq!(pick(a.clone(), Some(b.clone())).version, 6);
        assert_eq!(pick(b.clone(), Some(a.clone())).version, 6);
        assert_eq!(pick(a.clone(), Some(a.clone())).version, 5);
        assert_eq!(pick(a, None).version, 5);
    }

    #[test]
    fn builtin_parses() {
        assert!(builtin().rejected.is_empty());
    }

    #[test]
    fn rosie_names() {
        assert_eq!(parse_name("Lora-SemiBold"), ("Lora".into(), Slot::Medium));
        assert_eq!(
            parse_name("Crimson-BoldItalic"),
            ("Crimson".into(), Slot::BoldItalic)
        );
    }
}
