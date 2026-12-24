//! The core against mGBA's own build of its test suite (s3.amazonaws.com/mgba/
//! suite-latest.zip): the numbers the suite expects were measured with that build's code,
//! so a suite built here with another compiler (`mgba_suite.rs`) can differ in what its C
//! loops take. This one has a person at the keys: A runs the suite the menu is on, B goes
//! back, DOWN goes on to the next. What failed is in the save memory when it is done.
//! Point `INKBOY_MGBA_OFFICIAL` at the ROM; without it this passes without doing anything.

use inkboy_gba::{key, Gba};

/// The suites in the menu's order, and how many checks each makes.
const SUITES: &[(&str, u32)] = &[
    ("Memory", 1552),
    ("I/O read", 130),
    ("Timing", 2020),
    ("Timer count-up", 936),
    ("Timer IRQ", 90),
    ("Shifter", 140),
    ("Carry", 93),
    ("Multiply long", 72),
    ("BIOS math", 615),
    ("DMA", 1244),
    ("SIO register R/W", 90),
    ("SIO timing", 4),
    ("Misc. edge case", 12),
];

/// How many of each suite passed when last checked, interpreted and recompiled (on an ARM
/// processor): fewer is a step back.
const PASSED: &[(u32, u32)] = &[
    (1552, 1552),
    (130, 130),
    (2020, 2020),
    (936, 936),
    (90, 90),
    (140, 140),
    (93, 93),
    (72, 72),
    (615, 615),
    (1244, 1244),
    (90, 90),
    (4, 4),
    (8, 8),
];

#[test]
fn mgba_official() {
    let Some(rom) = std::env::var_os("INKBOY_MGBA_OFFICIAL") else {
        eprintln!("skipped: INKBOY_MGBA_OFFICIAL is not set");
        return;
    };
    let rom = std::fs::read(rom).unwrap();
    let run = |gba: &mut Gba, keys: u16, frames: u32| {
        gba.set_keys(keys);
        for _ in 0..frames {
            gba.run_frame(false);
        }
    };
    let mut failed = Vec::new();
    let only: Option<Vec<usize>> = std::env::var("ONLY")
        .ok()
        .map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect());
    for at in 0..SUITES.len() {
        if only.as_ref().is_some_and(|o| !o.contains(&at)) {
            failed.push(0);
            continue;
        }
        // The console anew for each suite: the save memory holds one's log, not all.
        let mut gba = Gba::new(rom.clone(), None).unwrap();
        run(&mut gba, 0, 120);
        for _ in 0..at {
            run(&mut gba, key::DOWN, 4);
            run(&mut gba, 0, 8);
        }
        run(&mut gba, key::A, 4);
        // The suite runs under the A press (it does not look at the keys meanwhile), and
        // is done when its log has stopped growing for a while.
        let (mut last, mut still) = (0, 0);
        let mut text = String::new();
        for _ in 0..60 * 600 {
            run(&mut gba, 0, 1);
            if let Some(save) = gba.changed_save() {
                let end = save.iter().position(|&b| b == 0).unwrap_or(save.len());
                text = String::from_utf8_lossy(&save[..end]).into_owned();
            }
            if text.len() != last {
                last = text.len();
                still = 0;
            } else {
                still += 1;
                if still > 240 {
                    break;
                }
            }
        }
        println!("SUITE {}\n{text}", SUITES[at].0);
        failed.push(text.matches(": FAIL").count() as u32);
    }
    let recompiled =
        cfg!(target_arch = "arm") && std::env::var_os("INKBOY_GBA_INTERPRET").is_none();
    for (i, &(name, total)) in SUITES.iter().enumerate() {
        let passed = total.saturating_sub(failed[i]);
        println!("RESULT {name} {passed}/{total}");
        let want = if recompiled { PASSED[i].1 } else { PASSED[i].0 };
        assert!(passed >= want, "{name}: {passed} passed, {want} before");
    }
}
