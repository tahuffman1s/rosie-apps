//! Hidden Word entry point. `HIDDENWORD_DEMO=<scene>` shows a scene with fixed words and a
//! fixed date (screenshots in the sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_hiddenword::ui::{demo, WordApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("HIDDENWORD_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => WordApp::from_env(&env),
    };
    rosie_app::run(app)
}
