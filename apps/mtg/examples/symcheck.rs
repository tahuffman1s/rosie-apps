//! Render every SVG in a folder as the app does: `cargo run -p rosie-mtg --example symcheck -- DIR`.
fn main() {
    let dir = std::env::args().nth(1).expect("folder");
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "svg") {
            let svg = std::fs::read(&p).unwrap_or_default();
            let r = std::panic::catch_unwind(|| {
                rosie_app::rosie_ui::svg::render_grey(&svg, 96).is_some()
            });
            println!("{} {r:?}", p.file_name().unwrap().to_string_lossy());
        }
    }
}
