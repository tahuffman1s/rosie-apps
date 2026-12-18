//! Conditional instructions that set the flags their own condition is of (ADCEQS, SUBNES):
//! a small program of them, as a reader of bits a byte at a time is written, run recompiled
//! and interpreted, must leave what the instructions say. Only an ARM processor recompiles;
//! elsewhere both runs are interpreted.

use inkboy_gba::Gba;

/// The program: 250 times round a loop, its sums left at the start of work memory.
fn program() -> Vec<u8> {
    let code: [u32; 15] = [
        0xE3A0_4000, // mov r4, #0
        0xE3A0_5001, // mov r5, #1
        0xE3A0_1000, // mov r1, #0
        0xE3A0_00FA, // mov r0, #250
        0xE095_5005, // loop: adds r5, r5, r5
        0x00B0_5000, // adceqs r5, r0, r0
        0x2084_4000, // addcs r4, r4, r0
        0x1250_1064, // subnes r1, r0, #100
        0xE084_4001, // add r4, r4, r1
        0xE250_0001, // subs r0, r0, #1
        0x1AFF_FFF8, // bne loop
        0xE3A0_1402, // mov r1, #0x02000000
        0xE581_4000, // str r4, [r1]
        0xE581_5004, // str r5, [r1, #4]
        0xEAFF_FFFE, // b .
    ];
    let mut rom = vec![0u8; 0x200];
    rom[..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes()); // b 0x080000C0
    for (i, w) in code.iter().enumerate() {
        rom[0xC0 + i * 4..0xC4 + i * 4].copy_from_slice(&w.to_le_bytes());
    }
    rom
}

/// What the program leaves, worked out from what its instructions mean.
fn expected() -> (u32, u32) {
    let (mut r0, mut r1, mut r4, mut r5) = (250u32, 0u32, 0u32, 1u32);
    while r0 != 0 {
        let (sum, mut c) = r5.overflowing_add(r5);
        r5 = sum;
        let mut z = r5 == 0;
        if z {
            let wide = r0 as u64 * 2 + c as u64;
            r5 = wide as u32;
            z = r5 == 0;
            c = wide >> 32 != 0;
        }
        if c {
            r4 = r4.wrapping_add(r0);
        }
        if !z {
            r1 = r0.wrapping_sub(100);
        }
        r4 = r4.wrapping_add(r1);
        r0 -= 1;
    }
    (r4, r5)
}

fn run(recompile: bool, check: bool) -> (u32, u32) {
    let mut gba = Gba::new(program(), None).unwrap();
    if !recompile {
        gba.interpret();
    }
    gba.set_checking(check);
    for _ in 0..3 {
        gba.run_frame(false);
    }
    (gba.peek(0x0200_0000), gba.peek(0x0200_0004))
}

#[test]
fn conditional_instructions_that_set_the_flags_run_as_they_say() {
    let want = expected();
    assert_eq!(run(false, false), want, "interpreted");
    assert_eq!(run(true, false), want, "recompiled");
    assert_eq!(run(true, true), want, "recompiled, checked");
}
