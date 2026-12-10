//! Fonts app entry point. `FONTS_DEMO=<scene>` shows seeded data without networking (screenshots in
//! the sim; scenes: list, list-world, detail, installed, progress, offline, error-space, remove-confirm).

use rosie_app::AppEnv;
use rosie_fonts::app::Fonts;

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("FONTS_DEMO") {
        Ok(scene) if !scene.is_empty() => Fonts::demo(&env, &scene),
        _ => Fonts::new(&env),
    };
    rosie_app::run(app)
}
