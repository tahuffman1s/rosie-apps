//! Almanac entry point. `ALMANAC_DEMO=<scene>` shows a scene at a fixed time and place
//! (screenshots in the sim; scenes in `ui::demo`).

use rosie_almanac::ui::{demo, AlmanacApp};
use rosie_app::AppEnv;

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("ALMANAC_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => AlmanacApp::from_env(&env),
    };
    rosie_app::run(app)
}
