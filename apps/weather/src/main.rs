//! Weather app entry point. `WEATHER_DEMO=<scene>` runs a demo scene on fixture data without
//! networking (screenshots in the sim; scenes in `ui::demo`).

use rosie_app::AppEnv;
use rosie_weather::ui::{demo, WeatherApp};

fn main() {
    let env = AppEnv::from_env();
    let app = match std::env::var("WEATHER_DEMO") {
        Ok(scene) if !scene.is_empty() => demo::scene(&env, &scene),
        _ => WeatherApp::from_env(&env),
    };
    rosie_app::run(app)
}
