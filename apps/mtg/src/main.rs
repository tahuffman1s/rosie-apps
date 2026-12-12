//! MTG app entry point. `MTG_DEMO=<scene>` shows a scene on fixture data without networking
//! (screenshots in the sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_mtg::ui::{demo, MtgApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("MTG_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => MtgApp::from_env(&env),
    };
    rosie_app::run(app)
}
