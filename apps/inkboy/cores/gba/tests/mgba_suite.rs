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

#[test]
fn mgba_suite() {
    let Some(log) = log() else {
        eprintln!("skipped: INKBOY_MGBA_SUITE is not set");
        return;
    };
    println!("{log}");
    assert!(log.contains("DONE"), "the suite never finished");
}
