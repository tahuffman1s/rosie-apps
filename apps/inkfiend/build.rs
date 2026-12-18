//! Compiles the engine (doom/, doomgeneric) into the app.
use std::path::Path;

fn main() {
    let dir = Path::new("doom");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("doom/")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "c"))
        .collect();
    files.sort();
    let mut b = cc::Build::new();
    b.files(&files)
        .include(dir)
        .define("NORMALUNIX", None)
        .define("LINUX", None)
        .define("_DEFAULT_SOURCE", None)
        // The engine's names stay out of the way of the app's (and of each other's warnings).
        .warnings(false)
        .flag_if_supported("-fno-strict-aliasing")
        .flag_if_supported("-Wno-implicit-function-declaration")
        .flag_if_supported("-Wno-incompatible-pointer-types")
        .flag_if_supported("-Wno-int-conversion")
        .flag_if_supported("-std=gnu99")
        .opt_level(2);
    b.compile("doomgeneric");
    println!("cargo:rerun-if-changed=doom");
    println!("cargo:rerun-if-changed=build.rs");
}
