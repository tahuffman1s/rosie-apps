//! OPDS app entry point. `OPDS_DEMO=<scene>` shows a scene on fixture data without networking
//! (screenshots in the sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_opds::ui::{demo, OpdsApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("OPDS_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => OpdsApp::from_env(&env),
    };
    rosie_app::run(app)
}
