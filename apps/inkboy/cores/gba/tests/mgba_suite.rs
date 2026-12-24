//! The core against mGBA's test suite (github.com/mgba-emu/suite, MIT), built to run its
//! suites without a person at the keys and write what it found to work memory: a line for
//! each failure, then "RESULT <suite> <passed>/<total>" for each suite.
//! The ROM is not kept here: point `INKBOY_MGBA_SUITE` at it and this runs and prints the
//! log; without it it passes without doing anything.

use inkboy_gba::Gba;

/// The suite's log, once it says DONE: it is kept in work memory, at the address in
/// `INKBOY_MGBA_LOG` (the build's `logbuf`).
fn log() -> Option<String> {
    let rom = std::fs::read(std::env::var_os("INKBOY_MGBA_SUITE")?).unwrap();
    let at = std::env::var("INKBOY_MGBA_LOG").expect("INKBOY_MGBA_LOG: where the log is");
    let at = u32::from_str_radix(at.trim_start_matches("0x"), 16).unwrap();
    let mut gba = Gba::new(rom, None).unwrap();
    let read = |gba: &Gba| {
        let mut out = Vec::new();
        'all: for w in (at..at + 0x30000).step_by(4) {
            for b in gba.peek(w).to_le_bytes() {
                if b == 0 {
                    break 'all;
                }
                out.push(b);
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    for i in 0..60 * 300 {
        gba.run_frame(false);
        if i % 60 == 0 && read(&gba).contains("DONE") {
            break;
        }
    }
    Some(read(&gba))
}

/// How many of each suite passed when last checked, interpreted and recompiled (on an ARM
/// processor): fewer is a step back. The timing ones differ (see the README).
const PASSED: &[(&str, u32, u32)] = &[
    ("Memory tests", 1552, 1552),
    ("I/O read tests", 130, 130),
    ("Timing tests", 2000, 2000),
    ("Timer count-up tests", 936, 936),
    ("Timer IRQ tests", 90, 90),
    ("Shifter tests", 140, 140),
    ("Carry tests", 93, 93),
    ("Multiply long tests", 72, 72),
    ("BIOS math tests", 615, 615),
    ("DMA tests", 1244, 1244),
];

#[test]
fn mgba_suite() {
    let Some(log) = log() else {
        eprintln!("skipped: INKBOY_MGBA_SUITE is not set");
        return;
    };
    println!("{log}");
    assert!(log.contains("DONE"), "the suite never finished");
    let recompiled =
        cfg!(target_arch = "arm") && std::env::var_os("INKBOY_GBA_INTERPRET").is_none();
    for &(name, interpreted, jit) in PASSED {
        let want = if recompiled { jit } else { interpreted };
        let line = log
            .lines()
            .find(|l| l.starts_with(&format!("RESULT {name} ")))
            .unwrap_or_else(|| panic!("{name}: no result"));
        let passed: u32 = line
            .rsplit(' ')
            .next()
            .unwrap()
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(passed >= want, "{name}: {passed} passed, {want} before");
    }
}
