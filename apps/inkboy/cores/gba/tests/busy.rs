//! The recompiler against the interpreter: a busy, game-like program (`tests/busy`, made for
//! this) run for a while both ways must end in the same place, with the same picture. Only an
//! ARM processor recompiles; elsewhere both runs are interpreted.

use inkboy_gba::Gba;

fn run(recompile: bool) -> (u32, u32, Vec<u16>) {
    let mut gba = Gba::new(include_bytes!("busy/busy.gba").to_vec(), None).unwrap();
    if !recompile {
        gba.interpret();
    }
    for i in 0..120 {
        gba.run_frame(i == 119);
    }
    // The program keeps a running checksum and how many times it went round.
    (
        gba.peek(0x0203_FFF0),
        gba.peek(0x0203_FFF4),
        gba.frame().to_vec(),
    )
}

#[test]
fn recompiled_runs_as_interpreted() {
    let (a, b) = (run(true), run(false));
    assert!(b.1 > 10, "the program went round {} times", b.1);
    assert_eq!((a.0, a.1), (b.0, b.1), "checksum and rounds");
    assert!(a.2 == b.2, "the pictures differ");
}
