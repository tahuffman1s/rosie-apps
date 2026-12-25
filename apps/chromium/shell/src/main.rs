use rosie_app::AppEnv;
use std::os::unix::process::CommandExt;

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args
        .next()
        .is_some_and(|a| a == eros_chromium::engine::AS_NOBODY)
    {
        // The engine starts the processes that run pages through this (engine.rs).
        let Some(program) = args.next() else {
            std::process::exit(2)
        };
        let e = std::process::Command::new(&program)
            .args(args)
            .gid(65534)
            .uid(65534)
            .exec();
        eprintln!("chromium: {}: {e}", program.to_string_lossy());
        std::process::exit(127);
    }
    let env = AppEnv::from_env();
    let app = eros_chromium::ui::Browser::start(&env);
    match eros_chromium::ui::run(app, env) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("chromium: {e}");
            std::process::exit(1);
        }
    }
}
