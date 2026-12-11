//! Feeds app entry point. `FEEDS_DEMO=<scene>` runs a demo scene on fixture data without
//! networking (screenshots in the sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_feeds::ui::{demo, FeedsApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("FEEDS_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => FeedsApp::from_env(&env),
    };
    rosie_app::run(app)
}
