//! The practice room: a tiny program of our own, built here byte by byte, that comes with
//! the app. A figure walks around a room with the direction pad, A makes it wave and B
//! turns the lights off, so the buttons can be tried before any game is on the reader. It
//! is also what the tests and screenshots play.

use std::collections::HashMap;

/// A few instructions' worth of assembler: bytes, labels, and jumps to labels.
#[derive(Default)]
struct Asm {
    out: Vec<u8>,
    labels: HashMap<&'static str, usize>,
    /// (where the operand is, label, relative)
    fixes: Vec<(usize, &'static str, bool)>,
}

impl Asm {
    fn b(&mut self, bytes: &[u8]) -> &mut Self {
        self.out.extend_from_slice(bytes);
        self
    }
    fn label(&mut self, name: &'static str) -> &mut Self {
        self.labels.insert(name, self.out.len());
        self
    }
    /// A relative jump: `op` is JR (0x18) or one of its conditional forms.
    fn jr(&mut self, op: u8, to: &'static str) -> &mut Self {
        self.out.push(op);
        self.fixes.push((self.out.len(), to, true));
        self.out.push(0);
        self
    }
    /// An instruction with a 16-bit address of a label (JP, LD HL, ...).
    fn abs(&mut self, op: u8, to: &'static str) -> &mut Self {
        self.out.push(op);
        self.fixes.push((self.out.len(), to, false));
        self.out.extend([0, 0]);
        self
    }
    fn finish(mut self) -> Vec<u8> {
        for (at, name, rel) in std::mem::take(&mut self.fixes) {
            let to = self.labels[name];
            if rel {
                let d = to as i64 - (at as i64 + 1);
                assert!((-128..=127).contains(&d), "jump to {name} is too far");
                self.out[at] = d as i8 as u8;
            } else {
                self.out[at..at + 2].copy_from_slice(&(to as u16).to_le_bytes());
            }
        }
        self.out
    }
}

/// A tile from eight rows of `.`, `-`, `+`, `#` (lightest to darkest).
fn tile(rows: [&str; 8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            let shade = match ch {
                b'-' => 1,
                b'+' => 2,
                b'#' => 3,
                _ => 0,
            };
            out[y * 2] |= (shade & 1) << (7 - x);
            out[y * 2 + 1] |= (shade >> 1) << (7 - x);
        }
    }
    out
}

const FLOOR: u8 = 1;
const WALL: u8 = 2;
const FIGURE: u8 = 3;
const WAVING: u8 = 4;
const LETTERS: u8 = 5;
const RUG: u8 = 11;

fn tiles() -> Vec<u8> {
    let all = [
        tile(["........"; 8]),
        tile([
            "........", "........", "..-.....", "........", "........", "......-.", "........",
            "........",
        ]),
        tile([
            "########", "#+++#+++", "#+++#+++", "########", "++#+++#+", "++#+++#+", "########",
            "#+++#+++",
        ]),
        tile([
            "..####..", ".#----#.", ".#-#-##.", ".#----#.", "..####..", ".#++++#.", ".#++++#.",
            "..#..#..",
        ]),
        tile([
            "..####.#", ".#----##", ".#-#-##.", ".#----#.", "..####..", ".#++++#.", ".#++++#.",
            "..#..#..",
        ]),
        // I N K B O Y
        tile([
            "........", ".######.", "...##...", "...##...", "...##...", "...##...", ".######.",
            "........",
        ]),
        tile([
            "........", ".##..##.", ".###.##.", ".######.", ".##.###.", ".##..##.", ".##..##.",
            "........",
        ]),
        tile([
            "........", ".##..##.", ".##.##..", ".####...", ".####...", ".##.##..", ".##..##.",
            "........",
        ]),
        tile([
            "........", ".#####..", ".##..##.", ".#####..", ".##..##.", ".##..##.", ".#####..",
            "........",
        ]),
        tile([
            "........", "..####..", ".##..##.", ".##..##.", ".##..##.", ".##..##.", "..####..",
            "........",
        ]),
        tile([
            "........", ".##..##.", ".##..##.", "..####..", "...##...", "...##...", "...##...",
            "........",
        ]),
        tile([
            "-+-+-+-+", "+-+-+-+-", "-+-+-+-+", "+-+-+-+-", "-+-+-+-+", "+-+-+-+-", "-+-+-+-+",
            "+-+-+-+-",
        ]),
    ];
    all.concat()
}

/// The program, as a complete game file.
pub fn rom() -> Vec<u8> {
    let tiles = tiles();
    let mut a = Asm::default();
    // 0x0100: the entry point, then the header (filled in below).
    a.b(&[0; 0x100]).b(&[0x00]).abs(0xC3, "start").b(&[0; 0x4C]);
    a.label("start").b(&[0xF3, 0x31, 0xFE, 0xFF]); // di; ld sp, FFFE
    a.label("to_blank")
        .b(&[0xF0, 0x44, 0xFE, 0x90])
        .jr(0x38, "to_blank"); // wait for line 144
    a.b(&[0xAF, 0xE0, 0x40]); // screen off

    // The tiles.
    a.abs(0x21, "tiles").b(&[0x11, 0x00, 0x80]).b(&[
        0x01,
        tiles.len() as u8,
        (tiles.len() >> 8) as u8,
    ]);
    a.label("copy")
        .b(&[0x2A, 0x12, 0x13, 0x0B, 0x78, 0xB1])
        .jr(0x20, "copy");
    // A floor everywhere.
    a.b(&[0x21, 0x00, 0x98, 0x01, 0x00, 0x04]);
    a.label("floor")
        .b(&[0x3E, FLOOR, 0x22, 0x0B, 0x78, 0xB1])
        .jr(0x20, "floor");
    // Walls along the top and bottom.
    a.b(&[0x21, 0x00, 0x98, 0x06, 20, 0x3E, WALL]);
    a.label("top").b(&[0x22, 0x05]).jr(0x20, "top");
    a.b(&[0x21, 0x20, 0x9A, 0x06, 20]);
    a.label("bottom").b(&[0x22, 0x05]).jr(0x20, "bottom");
    // And down both sides.
    a.b(&[0x21, 0x20, 0x98, 0x06, 16]);
    a.label("sides")
        .b(&[
            0x36, WALL, 0x11, 19, 0, 0x19, 0x36, WALL, 0x11, 13, 0, 0x19, 0x05,
        ])
        .jr(0x20, "sides");
    // A rug in the middle: four rows of eight.
    a.b(&[0x21, 0x06, 0x99, 0x0E, 4]);
    a.label("rug_row").b(&[0x06, 8, 0x3E, RUG]);
    a.label("rug").b(&[0x22, 0x05]).jr(0x20, "rug");
    a.b(&[0x11, 24, 0, 0x19, 0x0D]).jr(0x20, "rug_row");
    // The name on the far wall.
    a.b(&[0x21, 0x47, 0x98, 0x3E, LETTERS, 0x06, 6]);
    a.label("name").b(&[0x22, 0x3C, 0x05]).jr(0x20, "name");
    // No objects but ours.
    a.b(&[0x21, 0x00, 0xFE, 0x06, 160, 0xAF]);
    a.label("clear").b(&[0x22, 0x05]).jr(0x20, "clear");
    // The figure's colours on a colour console.
    a.abs(0x21, "lit").b(&[0x3E, 0x80, 0xE0, 0x6A, 0x06, 8]);
    a.label("figure_colours")
        .b(&[0x2A, 0xE0, 0x6B, 0x05])
        .jr(0x20, "figure_colours");
    // Shades, where the figure stands (FF80 across, FF81 down), screen on.
    a.b(&[0x3E, 0xE4, 0xE0, 0x47, 0xE0, 0x48]);
    a.b(&[0x3E, 84, 0xE0, 0x80, 0x3E, 120, 0xE0, 0x81]);
    a.b(&[0x3E, 0x93, 0xE0, 0x40]);

    a.label("frame")
        .b(&[0xF0, 0x44, 0xFE, 0x90])
        .jr(0x20, "frame");
    // Directions into B: right, left, up, down from bit 0.
    a.b(&[
        0x3E, 0x20, 0xE0, 0x00, 0xF0, 0x00, 0xF0, 0x00, 0x2F, 0xE6, 0x0F, 0x47,
    ]);
    a.b(&[0xF0, 0x80]);
    a.b(&[0xCB, 0x40])
        .jr(0x28, "not_right")
        .b(&[0x3C])
        .label("not_right");
    a.b(&[0xCB, 0x48])
        .jr(0x28, "not_left")
        .b(&[0x3D])
        .label("not_left");
    a.b(&[0xFE, 16])
        .jr(0x30, "x_low_ok")
        .b(&[0x3E, 16])
        .label("x_low_ok");
    a.b(&[0xFE, 153])
        .jr(0x38, "x_high_ok")
        .b(&[0x3E, 152])
        .label("x_high_ok");
    a.b(&[0xE0, 0x80, 0xF0, 0x81]);
    a.b(&[0xCB, 0x50])
        .jr(0x28, "not_up")
        .b(&[0x3D])
        .label("not_up");
    a.b(&[0xCB, 0x58])
        .jr(0x28, "not_down")
        .b(&[0x3C])
        .label("not_down");
    a.b(&[0xFE, 24])
        .jr(0x30, "y_low_ok")
        .b(&[0x3E, 24])
        .label("y_low_ok");
    a.b(&[0xFE, 145])
        .jr(0x38, "y_high_ok")
        .b(&[0x3E, 144])
        .label("y_high_ok");
    a.b(&[0xE0, 0x81]);
    // Buttons into C: A, B, select, start from bit 0.
    a.b(&[
        0x3E, 0x10, 0xE0, 0x00, 0xF0, 0x00, 0xF0, 0x00, 0x2F, 0xE6, 0x0F, 0x4F,
    ]);
    a.b(&[0x3E, FIGURE, 0xCB, 0x41])
        .jr(0x28, "not_a")
        .b(&[0x3E, WAVING])
        .label("not_a")
        .b(&[0xEA, 0x02, 0xFE]);
    a.b(&[0x3E, 0xE4, 0xCB, 0x49])
        .jr(0x28, "not_b")
        .b(&[0x3E, 0x1B])
        .label("not_b")
        .b(&[0xE0, 0x47]);
    // The same for a colour console, which has its own palettes (an older one ignores this).
    a.abs(0x21, "lit")
        .b(&[0xCB, 0x49])
        .jr(0x28, "lit_ok")
        .abs(0x21, "dark")
        .label("lit_ok");
    a.b(&[0x3E, 0x80, 0xE0, 0x68, 0x06, 8]);
    a.label("colours")
        .b(&[0x2A, 0xE0, 0x69, 0x05])
        .jr(0x20, "colours");
    // Start turns the figure to face the other way.
    a.b(&[0xAF, 0xCB, 0x59])
        .jr(0x28, "not_start")
        .b(&[0x3E, 0x20])
        .label("not_start")
        .b(&[0xEA, 0x03, 0xFE]);
    a.b(&[0xF0, 0x81, 0xEA, 0x00, 0xFE, 0xF0, 0x80, 0xEA, 0x01, 0xFE]);
    a.label("leave")
        .b(&[0xF0, 0x44, 0xFE, 0x90])
        .jr(0x28, "leave");
    a.abs(0xC3, "frame");
    // White, a pale green, a deep green, black; and the same back to front.
    a.label("lit")
        .b(&[0xFF, 0x7F, 0x94, 0x53, 0xC8, 0x31, 0x00, 0x00]);
    a.label("dark")
        .b(&[0x00, 0x00, 0xC8, 0x31, 0x94, 0x53, 0xFF, 0x7F]);
    a.label("tiles").b(&tiles);

    let mut rom = a.finish();
    rom.resize(0x8000, 0xFF);
    rom[0x134..0x144].copy_from_slice(b"PRACTICE ROOM\0\0\0");
    rom[0x143] = 0x00; // not a colour game
    rom[0x147] = 0x00; // no bank chip
    rom[0x148] = 0x00; // 32 KiB
    rom[0x149] = 0x00; // no save memory
    rom[0x14D] = rom[0x134..=0x14C]
        .iter()
        .fold(0u8, |s, b| s.wrapping_sub(*b).wrapping_sub(1));
    rom
}

#[cfg(test)]
mod tests {
    use crate::core::{button, GameBoy, W};

    fn figure(gb: &GameBoy) -> Option<(usize, usize)> {
        // The figure's hat is the only run of four darkest pixels with a light row above... simpler:
        // look for its outline tile by the two dark feet, two apart, on a floor or rug row.
        let f = gb.frame();
        (0..144 * W - 8)
            .find(|i| {
                f[*i] == 3
                    && f[i + 1] == 3
                    && f[i + 2] == 3
                    && f[i + 3] == 3
                    && f[i + W - 1] == 3
                    && f[i + W + 4] == 3
                    && f[i + W] == 1
            })
            .map(|i| (i % W, i / W))
    }

    #[test]
    fn the_figure_walks_and_stops_at_the_walls() {
        let mut gb = GameBoy::new(super::rom(), None).unwrap();
        assert_eq!(gb.title(), "PRACTICE ROOM");
        for _ in 0..10 {
            gb.run_frame(true);
        }
        let at = figure(&gb).expect("the figure is in the room");
        gb.set_buttons(button::RIGHT);
        for _ in 0..20 {
            gb.run_frame(true);
        }
        let moved = figure(&gb).unwrap();
        assert_eq!((moved.0 as i32 - at.0 as i32, moved.1), (20, at.1));
        // Held for long, it stops at the wall on the right.
        for _ in 0..300 {
            gb.run_frame(false);
        }
        gb.run_frame(true);
        assert_eq!(figure(&gb).unwrap().0, 152 - 8 + 2);
        gb.set_buttons(button::UP | button::LEFT);
        for _ in 0..5 {
            gb.run_frame(true);
        }
        let diag = figure(&gb).unwrap();
        assert_eq!((diag.0, diag.1), (152 - 8 + 2 - 5, moved.1 - 5));
    }

    #[test]
    fn b_turns_the_lights_off_and_a_state_brings_them_back() {
        let mut gb = GameBoy::new(super::rom(), None).unwrap();
        for _ in 0..10 {
            gb.run_frame(true);
        }
        let lit = gb.frame().to_vec();
        let state = gb.save_state();
        gb.set_buttons(button::B | button::DOWN);
        for _ in 0..10 {
            gb.run_frame(true);
        }
        assert_ne!(gb.frame(), &lit[..]);
        // The wall's darkest lines are now the lightest.
        assert_eq!(gb.frame()[0], 0);
        gb.load_state(&state).unwrap();
        gb.set_buttons(0);
        gb.run_frame(true);
        assert_eq!(gb.frame(), &lit[..]);
        // As a colour game it shows the same room, in its own colours.
        let mut rom = super::rom();
        rom[0x143] = 0x80;
        rom[0x14D] = rom[0x134..=0x14C]
            .iter()
            .fold(0u8, |s, b| s.wrapping_sub(*b).wrapping_sub(1));
        let mut color = GameBoy::new(rom, None).unwrap();
        (0..10).for_each(|_| color.run_frame(true));
        assert!(color.is_color());
        let (mut a, mut b) = (vec![0u8; lit.len()], vec![0u8; lit.len()]);
        color.grey(&mut a);
        gb.grey(&mut b);
        let shades = |v: &[u8]| {
            v.iter()
                .map(|g| (255 - *g as u16 + 42) / 85)
                .collect::<Vec<_>>()
        };
        assert_eq!(shades(&a), shades(&b));
        // A state cut short is refused and changes nothing.
        assert!(gb.load_state(&state[..state.len() - 9]).is_err());
        gb.run_frame(true);
        assert_eq!(gb.frame(), &lit[..]);
    }
}
