//! The core against Julian Smolka's GBA test programs (github.com/jsmolka/gba-tests, MIT).
//! They are not kept here: point `INKBOY_GBA_TEST_ROMS` at the unpacked collection and these
//! run; without it they pass without doing anything.
//!
//! Each program runs its tests in turn and stops in a loop with the number of the first that
//! failed in r12, or 0 when all passed.

use inkboy_gba::Gba;
use std::path::PathBuf;

fn rom(name: &str) -> Option<Vec<u8>> {
    let dir = PathBuf::from(std::env::var_os("INKBOY_GBA_TEST_ROMS")?);
    Some(std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}")))
}

/// The first failed test's number, or 0; None if the program never finished.
fn verdict(name: &str) -> Option<Option<u32>> {
    let mut gba = Gba::new(rom(name)?, None).unwrap();
    // On an ARM processor the code is recompiled: that is what is tested there.
    assert_eq!(
        gba.recompiled(),
        cfg!(target_arch = "arm") && std::env::var_os("INKBOY_GBA_INTERPRET").is_none()
    );
    for _ in 0..60 {
        gba.run_frame(false);
    }
    let (pc, r12) = (gba.pc(), gba.reg(12));
    gba.run_frame(false);
    // Stopped: the same tight loop a picture later.
    let stopped = gba.pc().abs_diff(pc) <= 8;
    Some(stopped.then_some(r12))
}

fn check(name: &str) {
    match verdict(name) {
        None => eprintln!("{name}: skipped, INKBOY_GBA_TEST_ROMS is not set"),
        Some(v) => assert_eq!(
            v,
            Some(0),
            "{name}: the first test to fail (None: never finished)"
        ),
    }
}

#[test]
fn arm() {
    check("arm/arm.gba");
}

#[test]
fn thumb() {
    check("thumb/thumb.gba");
}

#[test]
fn memory() {
    check("memory/memory.gba");
}

#[test]
fn bios() {
    check("bios/bios.gba");
}

/// Code run from video memory, and the pipeline: a program that rewrites the next two
/// instructions still runs the old ones (the NES classics count on it).
#[test]
fn nes() {
    check("nes/nes.gba");
}

#[test]
fn saves() {
    for name in [
        "save/none.gba",
        "save/sram.gba",
        "save/flash64.gba",
        "save/flash128.gba",
    ] {
        check(name);
    }
}
