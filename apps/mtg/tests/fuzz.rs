//! Random touches, long presses, swipes and keys: the app must never fall over. A few seeds by
//! default; `MTG_FUZZ=200 cargo test -p rosie-mtg --test fuzz` for a long run.

use std::path::Path;
use std::sync::Arc;

use rosie_app::rosie_platform::sim::headless_in;
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_mtg::net::Worker;
use rosie_mtg::ui::demo::{self, FixtureTransport};
use rosie_mtg::ui::MtgApp;

fn env_for(root: &Path) -> AppEnv {
    let r = root.to_string_lossy().to_string();
    let d = root.join("data").to_string_lossy().to_string();
    AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(d.clone()),
        "ROSIE_PLATFORM" => Some("sim".into()),
        "ROSIE_BOOKS" => Some(format!("{r}/books")),
        _ => None,
    })
}

fn script(seed: u64, steps: usize) -> String {
    let mut s = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut next = |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    let mut out = String::new();
    for _ in 0..steps {
        let (x, y) = (next(825), next(1200));
        match next(20) {
            0 => out += &format!("long {x} {y}\n"),
            1 => out += &format!("swipe {x} {y} {} {}\n", next(825), next(1200)),
            2 => out += "key back\n",
            3 => out += "key pageforward\n",
            4 => out += &format!("wait {}\n", 100 + next(3000)),
            // The tab bar and the top of the screen get their share.
            5 | 6 => out += &format!("tap {x} 1150\n"),
            _ => out += &format!("tap {x} {y}\n"),
        }
    }
    out
}

#[test]
fn random_use_never_panics() {
    let n: u64 = std::env::var("MTG_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    for seed in 1..=n {
        for scene in ["", "life", "collection", "results", "card"] {
            let d = tempfile::tempdir().unwrap();
            let env = env_for(d.path());
            let app = if scene.is_empty() {
                MtgApp::new(&env, Worker::new(Arc::new(FixtureTransport::default())))
            } else {
                demo::scene(&env, scene)
            };
            let text = script(seed, 150);
            let (p, h) = headless_in(d.path());
            h.borrow_mut().script = parse_script(&text).unwrap();
            let r =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_with(app, p, env)));
            assert!(
                matches!(r, Ok(Ok(_))),
                "seed {seed} scene {scene:?}:\n{text}"
            );
        }
    }
}
