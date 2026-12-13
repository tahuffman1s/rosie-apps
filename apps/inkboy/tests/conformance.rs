//! The core against the community's test programs. They are not kept in this repository:
//! point `INKBOY_TEST_ROMS` at a folder holding them and these run; without it they pass
//! without doing anything.
//!
//! Expected layout (any of it may be missing):
//!   cpu_instrs/*.gb, instr_timing.gb, mem_timing/*.gb, halt_bug.gb   report "Passed" on the link cable
//!   dmg-acid2.gb + dmg-acid2.bin, cgb-acid2.gbc + cgb-acid2.bin      picture after 120 frames

use inkboy::core::GameBoy;
use std::path::{Path, PathBuf};

fn roms() -> Option<PathBuf> {
    std::env::var_os("INKBOY_TEST_ROMS")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

fn find(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            find(&p, out);
        } else if matches!(p.extension().and_then(|e| e.to_str()), Some("gb" | "gbc")) {
            out.push(p);
        }
    }
}

/// Run until the program says how it went, or a minute and a half of game time passes.
fn verdict(path: &Path) -> String {
    let mut gb = GameBoy::new(std::fs::read(path).unwrap(), None).unwrap();
    gb.listen_serial();
    for _ in 0..5400 {
        gb.run_frame(false);
        let text = String::from_utf8_lossy(gb.serial()).to_string();
        if text.contains("Passed") || text.contains("Failed") {
            return text;
        }
    }
    format!("no verdict: {}", String::from_utf8_lossy(gb.serial()))
}

#[test]
fn programs_that_report_on_the_link_cable() {
    let Some(dir) = roms() else { return };
    let mut all = Vec::new();
    find(&dir, &mut all);
    all.sort();
    let mut failed = Vec::new();
    for p in all
        .iter()
        .filter(|p| !p.to_string_lossy().contains("acid2"))
    {
        let v = verdict(p);
        println!("{}: {}", p.display(), v.trim().replace('\n', " | "));
        if !v.contains("Passed") {
            failed.push(p.clone());
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

fn picture(dir: &Path, rom: &str, golden: &str) {
    let (rom, golden) = (dir.join(rom), dir.join(golden));
    if !rom.exists() || !golden.exists() {
        return;
    }
    let mut gb = GameBoy::new(std::fs::read(&rom).unwrap(), None).unwrap();
    for _ in 0..120 {
        gb.run_frame(true);
    }
    let want = std::fs::read(&golden).unwrap();
    let got: Vec<u16> = gb.frame().to_vec();
    let want: Vec<u16> = if want.len() == got.len() {
        want.iter().map(|b| *b as u16).collect()
    } else {
        want.chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect()
    };
    let wrong = got.iter().zip(&want).filter(|(a, b)| a != b).count();
    if wrong != 0 {
        // Show where, as a small map of the screen.
        for y in (0..144).step_by(4) {
            let row: String = (0..160)
                .step_by(2)
                .map(|x| {
                    if got[y * 160 + x] == want[y * 160 + x] {
                        '.'
                    } else {
                        '#'
                    }
                })
                .collect();
            println!("{row}");
        }
    }
    assert_eq!(wrong, 0, "{} differs in {wrong} pixels", rom.display());
}

#[test]
fn the_picture_tests() {
    let Some(dir) = roms() else { return };
    picture(&dir, "dmg-acid2.gb", "dmg-acid2.bin");
    picture(&dir, "cgb-acid2.gbc", "cgb-acid2.bin");
}
