//! Inkblot entry point. `INKBLOT_DEMO=<scene>` shows a scene with a fixed date (screenshots in
//! the sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_inkblot::ui::{demo, InkApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("INKBLOT_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => InkApp::new(&env),
    };
    rosie_app::run(app)
}
