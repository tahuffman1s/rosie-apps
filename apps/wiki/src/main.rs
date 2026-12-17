//! Wiki app entry point. `WIKI_DEMO=<scene>` shows a scene on made-up data without
//! networking (screenshots in the sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_wiki::ui::{demo, WikiApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("WIKI_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => WikiApp::from_env(&env),
    };
    rosie_app::run(app)
}
