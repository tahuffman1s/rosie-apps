//! The switches that trade exactness for speed: half the lines drawn, no wait states, and
//! Fast mode with its table of games' wait loops.

use inkboy_gba::Gba;

const W: usize = 240;

fn picture(half: bool) -> Vec<u16> {
    let mut gba = Gba::new(include_bytes!("picture/game.gba").to_vec(), None).unwrap();
    gba.interpret();
    gba.set_half_lines(half);
    for i in 0..60 {
        gba.run_frame(i >= 58);
    }
    gba.frame().to_vec()
}

#[test]
fn half_the_lines_are_drawn_and_each_shown_twice() {
    let (all, half) = (picture(false), picture(true));
    for l in 0..160 {
        let want = &all[(l & !1) * W..((l & !1) + 1) * W];
        assert!(&half[l * W..(l + 1) * W] == want, "line {l}");
    }
}

fn rounds(no_waits: bool) -> u32 {
    let mut gba = Gba::new(include_bytes!("busy/busy.gba").to_vec(), None).unwrap();
    gba.interpret();
    gba.set_no_waits(no_waits);
    for _ in 0..120 {
        gba.run_frame(false);
    }
    gba.peek(0x0203_FFF4)
}

#[test]
fn with_no_wait_states_a_busy_game_does_more() {
    let (normal, quick) = (rounds(false), rounds(true));
    assert!(
        quick > normal,
        "{quick} rounds with none, {normal} with them"
    );
}

#[test]
fn fast_mode_runs_the_game() {
    let mut gba = Gba::new(include_bytes!("busy/busy.gba").to_vec(), None).unwrap();
    gba.set_fast(true);
    assert!(gba.fast());
    for _ in 0..120 {
        gba.run_frame(false);
    }
    assert!(gba.peek(0x0203_FFF4) > 10);
}

#[test]
fn the_games_with_a_known_wait_loop() {
    let mut rom = include_bytes!("busy/busy.gba").to_vec();
    assert!(!Gba::new(rom.clone(), None).unwrap().has_idle_loop());
    rom[0xAC..0xB0].copy_from_slice(b"BPEE");
    let sum = rom[0xA0..0xBD].iter().fold(0u8, |s, b| s.wrapping_sub(*b));
    rom[0xBD] = sum.wrapping_sub(0x19);
    assert!(Gba::new(rom, None).unwrap().has_idle_loop());
}
