//! The core against the community's test programs. They are not kept in this repository:
//! point `INKBOY_TEST_ROMS` at a folder holding them and these run; without it they pass
//! without doing anything.
//!
//! Expected layout (any of it may be missing):
//!   cpu_instrs/*.gb, instr_timing.gb, mem_timing/*.gb, halt_bug.gb   report "Passed" on the link cable
//!   dmg-acid2.gb + dmg-acid2.bin, cgb-acid2.gbc + cgb-acid2.bin      picture after 120 frames
//!
//! `INKBOY_TEST_SUITES` is for the whole collection (github.com/c-sp/game-boy-test-roms,
//! unpacked): every program named in `tests/passing.txt` must still pass. The list is what
//! passes today, not what should; `cargo run --release --example survey -- <folder> <kind>`
//! shows the rest.
//!
//! Three tests need nothing: states saved by earlier versions of the core still load, and
//! a state saved after a copy to object memory comes back.

use inkboy::core::{model_for_test, GameBoy};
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

/// How a program from the collection went, by the custom of its suite.
fn collected(dir: &Path, name: &str) -> String {
    let Ok(rom) = std::fs::read(dir.join(name)) else {
        return "missing".into();
    };
    // The file name may say which console the program is written for.
    let mut gb = match model_for_test(name) {
        Some(model) => GameBoy::with_model(rom, None, model),
        None => GameBoy::new(rom, None),
    }
    .unwrap();
    gb.listen_serial();
    let suite = name.split('/').next().unwrap();
    match suite {
        // A do-nothing instruction with a known row of numbers in the registers.
        "mooneye-test-suite" | "mooneye-test-suite-wilbertpol" | "same-suite" | "age-test-roms" => {
            match gb.run_to_marker(7200) {
                Some([3, 5, 8, 13, 21, 34]) => "Passed".into(),
                Some(r) => format!("registers {r:02x?}"),
                None => "no verdict".into(),
            }
        }
        // A byte in memory: 1 for yes, FF for no.
        "gbmicrotest" => {
            for _ in 0..4 {
                gb.run_frame(false);
            }
            match gb.peek(0xFF82) {
                1 => "Passed".into(),
                _ => format!("got {:02x}, want {:02x}", gb.peek(0xFF80), gb.peek(0xFF81)),
            }
        }
        // Words on the link cable, or in the cartridge's memory after a signature.
        _ => {
            for _ in 0..7200 {
                gb.run_frame(false);
                let mut text = String::from_utf8_lossy(gb.serial()).to_string();
                if [0xA001, 0xA002, 0xA003].map(|a| gb.peek(a)) == [0xDE, 0xB0, 0x61]
                    && gb.peek(0xA000) != 0x80
                {
                    text = (0xA004..0xC000)
                        .map(|a| gb.peek(a))
                        .take_while(|b| *b != 0)
                        .map(|b| b as char)
                        .collect();
                }
                if text.contains("Passed") || text.contains("Failed") {
                    return text;
                }
            }
            "no verdict".into()
        }
    }
}

#[test]
fn what_passed_still_passes() {
    let Some(dir) = std::env::var_os("INKBOY_TEST_SUITES").map(PathBuf::from) else {
        return;
    };
    let mut failed = Vec::new();
    for name in include_str!("passing.txt").lines() {
        let v = collected(&dir, name);
        if !v.contains("Passed") {
            failed.push(format!("{name}: {}", v.trim().replace('\n', " | ")));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The picture a program from the collection ends on, as one number. `how` is a count of
/// pictures to run for, or `marker` for programs that say when they are done.
fn shown(dir: &Path, name: &str, how: &str, exact: bool) -> Option<u64> {
    let mut gb = GameBoy::new(std::fs::read(dir.join(name)).ok()?, None).unwrap();
    gb.draw_exactly(exact);
    match how.parse::<u32>() {
        Ok(frames) => (0..frames).for_each(|_| gb.run_frame(true)),
        Err(_) => {
            gb.draw_to_marker(2000);
        }
    }
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for b in gb.frame().iter().flat_map(|p| p.to_le_bytes()) {
        sum = (sum ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    Some(sum)
}

/// `tests/pictures.txt` lists programs that are judged by eye, each with the sum of the
/// picture that was once compared, dot for dot, with the reference picture that comes
/// with the collection. Every one must still give that picture, drawn a line at a time
/// and drawn dot by dot.
#[test]
fn the_pictures_still_match() {
    let Some(dir) = std::env::var_os("INKBOY_TEST_SUITES").map(PathBuf::from) else {
        return;
    };
    let mut failed = Vec::new();
    for line in include_str!("pictures.txt").lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() != 3 || f[0].starts_with('#') {
            continue;
        }
        let want = u64::from_str_radix(f[0], 16).unwrap();
        for exact in [false, true] {
            match shown(&dir, f[2], f[1], exact) {
                Some(got) if got == want => {}
                Some(got) => failed.push(format!("{} (exact: {exact}): {got:016x}", f[2])),
                None => failed.push(format!("{}: missing", f[2])),
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A game that counts in memory for ever, with the timer running.
fn counting_game() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    let code = [
        0x3E, 0x05, 0xE0, 0x07, // TAC = 5
        0x21, 0x00, 0xC0, // HL = C000
        0x34, // loop: INC (HL)
        0x20, 0xFD, // JR NZ, loop
        0x2C, 0x34, 0x2D, // INC L; INC (HL); DEC L
        0x18, 0xF8, // JR loop
    ];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
    rom[0x150..0x150 + code.len()].copy_from_slice(&code);
    rom[0x14D] = rom[0x134..0x14D]
        .iter()
        .fold(0u8, |a, b| a.wrapping_sub(*b).wrapping_sub(1));
    rom
}

#[test]
fn a_state_from_the_first_version_still_loads() {
    // Saved by version 0.2.1 half a second into the counting game; kept as runs of
    // (length, byte).
    let state: Vec<u8> = include_bytes!("v1-state.rle")
        .chunks(3)
        .flat_map(|c| std::iter::repeat_n(c[2], u16::from_le_bytes([c[0], c[1]]) as usize))
        .collect();
    assert_eq!((state.len(), state[4]), (95798, 1));
    let mut gb = GameBoy::new(counting_game(), None).unwrap();
    gb.load_state(&state).unwrap();
    // It was half a second in: the slow counter had moved, and the timer was set.
    let high = gb.peek(0xC001);
    assert!(high > 0, "the count came back");
    assert_eq!(gb.peek(0xFF07) & 7, 5);
    // And it goes on counting from there.
    for _ in 0..30 {
        gb.run_frame(true);
    }
    assert!(gb.peek(0xC001) > high);
    // What is saved now is the new kind, and comes back as the same moment.
    let now = gb.save_state();
    assert_eq!(now[4], 3);
    let mut other = GameBoy::new(counting_game(), None).unwrap();
    other.load_state(&now).unwrap();
    assert_eq!(other.save_state(), now);
    // A cut-off old state is refused and changes nothing.
    assert!(other.load_state(&state[..state.len() - 1]).is_err());
    assert_eq!(other.save_state(), now);
}

/// Runs of (length, byte), as the state fixtures are kept.
fn unrle(data: &[u8]) -> Vec<u8> {
    data.chunks(3)
        .flat_map(|c| std::iter::repeat_n(c[2], u16::from_le_bytes([c[0], c[1]]) as usize))
        .collect()
}

#[test]
fn a_state_from_versions_0_3_and_0_4_still_loads() {
    // Saved by version 0.4.0 half a second into the counting game. Its version number
    // is 2, as 0.5.0's is, in an earlier layout. Work memory wakes up with the same noise
    // every time; it is kept without it, and put back here.
    let mut state = unrle(include_bytes!("v2-early-state.rle"));
    assert_eq!((state.len(), state[4]), (95828, 2));
    let mut noise = 0x2545_F491_4F6C_DD1Du64;
    for b in &mut state[62838..62838 + 0x8000] {
        noise ^= noise << 13;
        noise ^= noise >> 7;
        noise ^= noise << 17;
        *b ^= (noise >> 32) as u8;
    }
    let mut gb = GameBoy::new(counting_game(), None).unwrap();
    gb.load_state(&state).unwrap();
    let high = gb.peek(0xC001);
    assert!(high > 0, "the count came back");
    assert_eq!(gb.peek(0xFF07) & 7, 5);
    // And it goes on counting from there (a byte, moving about eleven a picture).
    for _ in 0..10 {
        gb.run_frame(true);
    }
    let moved = gb.peek(0xC001).wrapping_sub(high);
    assert!((80..150).contains(&moved), "moved {moved}");
    let now = gb.save_state();
    let mut other = GameBoy::new(counting_game(), None).unwrap();
    other.load_state(&now).unwrap();
    assert_eq!(other.save_state(), now);
    assert!(other.load_state(&state[..state.len() - 1]).is_err());
    assert_eq!(other.save_state(), now);
}

/// The counting game, after a copy to object memory from a routine in high memory, as
/// nearly every game makes one each picture.
fn copying_game() -> Vec<u8> {
    let mut rom = counting_game();
    let code = [
        0x0E, 0x80, // LD C,80
        0x21, 0x80, 0x01, // HL = 0180
        0x06, 0x08, // B = 8
        0x2A, 0xE2, 0x0C, 0x05, 0x20, 0xFA, // copy the routine to FF80
        0x3E, 0xC0, 0xCD, 0x80, 0xFF, // A = C0; CALL FF80
        0x3E, 0x05, 0xE0, 0x07, // TAC = 5
        0x21, 0x00, 0xC0, // HL = C000
        0x34, 0x20, 0xFD, 0x2C, 0x34, 0x2D, 0x18, 0xF8, // count
    ];
    // LDH (46),A, then wait out the copy's 160 cycles.
    let routine = [0xE0, 0x46, 0x3E, 0x28, 0x3D, 0x20, 0xFD, 0xC9];
    rom[0x150..0x150 + code.len()].copy_from_slice(&code);
    rom[0x180..0x188].copy_from_slice(&routine);
    rom
}

#[test]
fn a_state_after_a_copy_to_object_memory_loads() {
    let mut gb = GameBoy::new(copying_game(), None).unwrap();
    for _ in 0..30 {
        gb.run_frame(true);
    }
    assert!(
        gb.peek(0xC001) > 0,
        "the copy was over and the count went on"
    );
    let state = gb.save_state();
    assert_eq!(state[4], 3);
    let mut other = GameBoy::new(copying_game(), None).unwrap();
    other.load_state(&state).unwrap();
    assert_eq!(other.save_state(), state);
    // A state written by 0.5.0, version 2 in the same layout, loads too.
    let mut v2 = state.clone();
    v2[4] = 2;
    other.load_state(&v2).unwrap();
    assert_eq!(other.save_state(), state);
}
