//! Dictionaries app entry point. `DICTIONARIES_DEMO=<scene>` shows seeded data without
//! networking (simulator screenshots; see `sim/`).

use rosie_app::AppEnv;
use rosie_dictionaries::app::DictApp;

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("DICTIONARIES_DEMO") {
        Ok(scene) if !scene.is_empty() => rosie_dictionaries::demo::app(&env, &scene),
        _ => DictApp::new(&env),
    };
    rosie_app::run(app)
}
