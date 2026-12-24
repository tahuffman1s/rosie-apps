//! The recompiler's self-check over games and test programs (with INKBOY_SELFCHECK_ROMS:
//! files or folders, apart by `:`): what it finds unlike the interpreter is printed, and
//! how much slower checking makes the start.

use std::time::Instant;

use inkboy_gba::Gba;

fn roms() -> Vec<std::path::PathBuf> {
    let Ok(list) = std::env::var("INKBOY_SELFCHECK_ROMS") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in list.split(':') {
        let p = std::path::PathBuf::from(p);
        if p.is_dir() {
            for e in std::fs::read_dir(&p).unwrap() {
                let f = e.unwrap().path();
                if f.extension().is_some_and(|x| x == "gba") {
                    out.push(f);
                }
            }
        } else if p.exists() {
            out.push(p);
        }
    }
    out.sort();
    out
}

#[test]
fn the_recompiler_agrees_with_the_interpreter() {
    let frames: u32 = std::env::var("INKBOY_SELFCHECK_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    for rom in roms() {
        let data = std::fs::read(&rom).unwrap();
        let mut g = Gba::new(data, None).unwrap();
        g.set_checking(std::env::var_os("INKBOY_SELFCHECK_OFF").is_none());
        if !g.recompiled() {
            eprintln!("no recompiler here");
            return;
        }
        let t = Instant::now();
        let mut found = Vec::new();
        for f in 0..frames {
            // Buttons now and then, so menus are left.
            let keys = match f % 120 {
                30..=33 => inkboy_gba::key::START,
                60..=63 => inkboy_gba::key::A,
                90..=95 => inkboy_gba::key::RIGHT,
                _ => 0,
            };
            g.set_keys(keys);
            g.run_frame(f % 4 == 0);
            found.extend(g.take_log());
        }
        eprintln!(
            "{}: {frames} pictures in {:?}, {} unlike",
            rom.display(),
            t.elapsed(),
            found.len()
        );
        for w in found.iter().take(12) {
            eprintln!("  {w}");
        }
    }
}
