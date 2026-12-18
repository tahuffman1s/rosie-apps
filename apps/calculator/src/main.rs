//! Calculator entry point. `CALCULATOR_DEMO=<scene>` shows a fixed scene (screenshots in the
//! sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_calculator::ui::{demo, CalcApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("CALCULATOR_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => CalcApp::from_env(&env),
    };
    rosie_app::run(app)
}
