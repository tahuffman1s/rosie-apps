//! Inkboy entry point. `INKBOY_DEMO=<scene>` shows a scene with made-up games (screenshots
//! in the sim; scenes in `ui::demo`).

use inkboy::ui::{demo, InkApp};
use rosie_app::AppEnv;

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("INKBOY_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => InkApp::from_env(&env),
    };
    rosie_app::run(app)
}
