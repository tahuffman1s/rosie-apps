//! The core against DenSinH's FuzzARM (github.com/DenSinH/FuzzARM, MIT): ROMs of 10000
//! random instructions each, with the results the console gives. On a wrong one it stops
//! and writes it at the start of external work memory: 'AAAA' or 'TTTT', the instruction,
//! what went in, what came out and what should have. Point `INKBOY_FUZZARM` at a checkout;
//! without it this passes without doing anything.

use inkboy_gba::Gba;

fn check(name: &str) {
    let Some(dir) = std::env::var_os("INKBOY_FUZZARM") else {
        eprintln!("{name}: skipped, INKBOY_FUZZARM is not set");
        return;
    };
    let rom = std::fs::read(std::path::Path::new(&dir).join(name)).unwrap();
    let mut gba = Gba::new(rom, None).unwrap();
    for _ in 0..60 * 20 {
        gba.run_frame(false);
    }
    let word = |i: u32| gba.peek(0x0200_0000 + i * 4);
    let mark = word(0);
    if mark == 0x4141_4141 || mark == 0x5454_5454 {
        let text = |a: u32, b: u32| {
            (a..b)
                .flat_map(|i| word(i).to_le_bytes())
                .map(|b| b as char)
                .collect::<String>()
        };
        let regs: Vec<String> = (4..16).map(|i| format!("{:08x}", word(i))).collect();
        panic!(
            "{name}: {} '{}' in r0-r2,cpsr {:?}, got r3,r4,_,cpsr {:?}, wanted {:?}",
            if mark == 0x4141_4141 { "ARM" } else { "Thumb" },
            text(1, 4),
            &regs[0..4],
            &regs[4..8],
            &regs[8..12]
        );
    }
}

#[test]
fn arm_data_processing() {
    check("ARM_DataProcessing.gba");
}

#[test]
fn arm_any() {
    check("ARM_Any.gba");
}

#[test]
fn thumb_data_processing() {
    check("THUMB_DataProcessing.gba");
}

#[test]
fn thumb_any() {
    check("THUMB_Any.gba");
}

#[test]
fn both() {
    check("FuzzARM.gba");
}
