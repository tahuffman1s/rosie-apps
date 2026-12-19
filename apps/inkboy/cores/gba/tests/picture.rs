//! The picture, held still: two programs made for this (`tests/picture`: a usual game's
//! screen of four tile backgrounds, objects and a blend; and every display register, the
//! objects and video memory set at random each picture, through all six modes) must draw
//! the pictures they drew when this was written. Lines that would come out the same are not
//! drawn again: a picture drawn after others that were only run must be the one drawn when
//! every picture is, and a screen standing still is drawn once. With `INKBOY_PICTURE_TIME`, how long the
//! pictures take is printed too.

use inkboy_gba::Gba;

fn fnv(h: &mut u64, frame: &[u16]) {
    for c in frame {
        *h = (*h ^ *c as u64).wrapping_mul(0x0000_0100_0000_01B3);
    }
}

fn run(rom: &[u8], frames: u32) -> u64 {
    let mut gba = Gba::new(rom.to_vec(), None).unwrap();
    gba.interpret();
    // Filling video memory takes the program a while.
    for _ in 0..40 {
        gba.run_frame(false);
    }
    let t = std::time::Instant::now();
    let mut h = 0xCBF2_9CE4_8422_2325;
    for _ in 0..frames {
        gba.run_frame(true);
        fnv(&mut h, gba.frame());
    }
    if std::env::var_os("INKBOY_PICTURE_TIME").is_some() {
        eprintln!("{frames} pictures in {:?}", t.elapsed());
    }
    h
}

#[test]
fn a_games_screen() {
    assert_eq!(run(include_bytes!("picture/game.gba"), 300), 7719321699576277884);
}

#[test]
fn every_register_at_random() {
    assert_eq!(run(include_bytes!("picture/random.gba"), 1200), 17461646867655524281);
}

/// The pictures of `rom`, every `nth` drawn, the rest only run.
fn drawn(rom: &[u8], frames: u32, nth: u32) -> Vec<Vec<u16>> {
    let mut gba = Gba::new(rom.to_vec(), None).unwrap();
    gba.interpret();
    let mut out = Vec::new();
    for f in 0..40 + frames {
        gba.run_frame(f % nth == 0);
        if f >= 40 && f % nth == 0 {
            out.push(gba.frame().to_vec());
        }
    }
    out
}

#[test]
fn a_picture_drawn_now_and_then_is_the_one_drawn_every_time() {
    let rom = include_bytes!("picture/random.gba");
    let (all, some) = (drawn(rom, 360, 1), drawn(rom, 360, 3));
    assert_eq!(some.len(), 120);
    for (i, p) in some.iter().enumerate() {
        assert!(*p == all[i * 3 + 2], "picture {i}");
    }
}

#[test]
fn a_screen_standing_still_is_drawn_once() {
    let rom = include_bytes!("picture/still.gba");
    let pictures = drawn(rom, 60, 1);
    assert!(pictures.windows(2).all(|w| w[0] == w[1]));
    // And it is the game's screen, not an empty one.
    let mut colours = pictures[0].clone();
    colours.sort_unstable();
    colours.dedup();
    assert!(colours.len() > 100);
    run(rom, 300);
}
