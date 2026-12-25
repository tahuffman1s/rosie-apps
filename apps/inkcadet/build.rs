//! Compiles the engine (cadet/, SpaceCadetPinball) into the app.
use std::path::Path;

fn main() {
    let dir = Path::new("cadet");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("cadet/")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let mut b = cc::Build::new();
    b.cpp(true)
        .std("c++14")
        .files(&files)
        .include(dir)
        .warnings(false)
        // The engine reads its data file through casts, and its asserts are for its authors.
        .flag_if_supported("-fno-strict-aliasing")
        .define("NDEBUG", None)
        .opt_level(2);
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("arm") {
        // The reader's processor: its physics is single floats all through.
        b.flag_if_supported("-mtune=cortex-a7");
        // One static program: the C++ library goes in too.
        b.cpp_link_stdlib(None);
    }
    b.compile("cadet");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("arm") {
        let gxx = b.get_compiler();
        let out = gxx
            .to_command()
            .arg("-print-file-name=libstdc++.a")
            .output()
            .expect("the C++ compiler");
        let lib = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if let Some(d) = Path::new(&lib).parent().filter(|d| d.is_absolute()) {
            println!("cargo:rustc-link-search=native={}", d.display());
        }
        println!("cargo:rustc-link-lib=static=stdc++");
    }
    println!("cargo:rerun-if-changed=cadet");
    println!("cargo:rerun-if-changed=build.rs");
}
