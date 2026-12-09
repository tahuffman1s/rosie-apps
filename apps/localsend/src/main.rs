//! LocalSend app entry point. `LOCALSEND_DEMO=<scene>` shows seeded data without networking
//! (screenshots in the sim; scenes: home, offer, nearby, picker, progress, done).

use rosie_app::AppEnv;
use rosie_localsend::app::LocalSend;

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("LOCALSEND_DEMO") {
        Ok(scene) if !scene.is_empty() => LocalSend::demo(&env, &scene),
        _ => LocalSend::new(&env, true),
    };
    rosie_app::run(app)
}
