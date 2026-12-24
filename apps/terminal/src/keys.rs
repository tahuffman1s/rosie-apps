//! Keyboard input to terminal byte sequences.

use rosie_app::TypedKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Tab,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1..F12
    F(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };
    pub const CTRL: Mods = Mods {
        ctrl: true,
        alt: false,
        shift: false,
    };
    pub const ALT: Mods = Mods {
        ctrl: false,
        alt: true,
        shift: false,
    };

    /// xterm modifier parameter (1 = none).
    fn param(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8
    }
}

/// Encode a key press. `app_cursor` is DECCKM (see `Screen::app_cursor`).
pub fn encode_key(key: Key, mods: Mods, app_cursor: bool) -> Vec<u8> {
    let m = mods.param();
    let csi_final = |c: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{}{}", m, c as char).into_bytes()
        } else if app_cursor {
            vec![0x1b, b'O', c]
        } else {
            vec![0x1b, b'[', c]
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[{};{}~", n, m).into_bytes()
        } else {
            format!("\x1b[{}~", n).into_bytes()
        }
    };
    match key {
        Key::Char(c) => {
            let mut out = Vec::new();
            if mods.alt {
                out.push(0x1b);
            }
            if mods.ctrl {
                if let Some(b) = ctrl_byte(c) {
                    out.push(b);
                    return out;
                }
            }
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            out
        }
        Key::Enter => alt_prefix(mods, vec![b'\r']),
        Key::Backspace => alt_prefix(mods, vec![if mods.ctrl { 0x08 } else { 0x7f }]),
        Key::Tab => {
            if mods.shift {
                b"\x1b[Z".to_vec()
            } else {
                alt_prefix(mods, vec![b'\t'])
            }
        }
        Key::Esc => vec![0x1b],
        Key::Up => csi_final(b'A'),
        Key::Down => csi_final(b'B'),
        Key::Right => csi_final(b'C'),
        Key::Left => csi_final(b'D'),
        Key::Home => csi_final(b'H'),
        Key::End => csi_final(b'F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n) => match n {
            1..=4 => {
                let c = b'P' + (n - 1);
                if m > 1 {
                    format!("\x1b[1;{}{}", m, c as char).into_bytes()
                } else {
                    vec![0x1b, b'O', c]
                }
            }
            5 => tilde(15),
            6 => tilde(17),
            7 => tilde(18),
            8 => tilde(19),
            9 => tilde(20),
            10 => tilde(21),
            11 => tilde(23),
            12 => tilde(24),
            _ => Vec::new(),
        },
    }
}

fn alt_prefix(mods: Mods, mut b: Vec<u8>) -> Vec<u8> {
    if mods.alt {
        b.insert(0, 0x1b);
    }
    b
}

fn ctrl_byte(c: char) -> Option<u8> {
    match c {
        'a'..='z' => Some(c as u8 - b'a' + 1),
        'A'..='Z' => Some(c as u8 - b'A' + 1),
        '@' | ' ' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '7' | '/' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// The character a key types without modifiers beyond Shift, US layout. Used when the
/// platform gives no `ch` (letters and the like while Ctrl or Alt is held).
fn base_char(code: u16, shift: bool) -> Option<char> {
    const LETTERS: &str = "qwertyuiop";
    const HOME_ROW: &str = "asdfghjkl";
    const BOTTOM: &str = "zxcvbnm";
    let c = match code {
        16..=25 => LETTERS.as_bytes()[(code - 16) as usize] as char,
        30..=38 => HOME_ROW.as_bytes()[(code - 30) as usize] as char,
        44..=50 => BOTTOM.as_bytes()[(code - 44) as usize] as char,
        2..=10 => {
            return Some(if shift {
                b")!@#$%^&*("
                    .get((code - 1) as usize)
                    .map_or('?', |b| *b as char)
            } else {
                (b'1' + (code - 2) as u8) as char
            })
        }
        11 => return Some(if shift { ')' } else { '0' }),
        12 => return Some(if shift { '_' } else { '-' }),
        26 => return Some(if shift { '{' } else { '[' }),
        27 => return Some(if shift { '}' } else { ']' }),
        43 => return Some(if shift { '|' } else { '\\' }),
        53 => return Some(if shift { '?' } else { '/' }),
        57 => return Some(' '),
        _ => return None,
    };
    Some(if shift { c.to_ascii_uppercase() } else { c })
}

/// Translate a USB keyboard key (evdev code) into a terminal key and modifiers. `None` for
/// key-ups, modifier keys and keys the terminal has no use for.
pub fn from_typed(t: &TypedKey) -> Option<(Key, Mods)> {
    if !t.down {
        return None;
    }
    let mods = Mods {
        ctrl: t.mods.ctrl,
        alt: t.mods.alt,
        shift: t.mods.shift,
    };
    let key = match t.code {
        28 | 96 => Key::Enter,
        14 => Key::Backspace,
        15 => Key::Tab,
        1 => Key::Esc,
        103 => Key::Up,
        108 => Key::Down,
        105 => Key::Left,
        106 => Key::Right,
        102 => Key::Home,
        107 => Key::End,
        104 => Key::PageUp,
        109 => Key::PageDown,
        110 => Key::Insert,
        111 => Key::Delete,
        59..=68 => Key::F((t.code - 58) as u8),
        87 => Key::F(11),
        88 => Key::F(12),
        _ => {
            // Printable. With Ctrl or Alt held the platform gives no letter: look it up.
            let c = t.ch.or_else(|| {
                if mods.ctrl || mods.alt {
                    base_char(t.code, mods.shift)
                } else {
                    None
                }
            })?;
            // Shift is already in the character.
            return Some((
                Key::Char(c),
                Mods {
                    shift: false,
                    ..mods
                },
            ));
        }
    };
    Some((key, mods))
}

/// The bytes to send for a keyboard key, or `None` when it sends nothing.
pub fn typed_bytes(t: &TypedKey, app_cursor: bool) -> Option<Vec<u8>> {
    let (key, mods) = from_typed(t)?;
    let b = encode_key(key, mods, app_cursor);
    (!b.is_empty()).then_some(b)
}

/// Wrap pasted text, honouring bracketed paste mode.
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    let body = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let mut v = b"\x1b[200~".to_vec();
        v.extend_from_slice(body.as_bytes());
        v.extend_from_slice(b"\x1b[201~");
        v
    } else {
        body.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_ctrl() {
        assert_eq!(encode_key(Key::Char('a'), Mods::NONE, false), b"a");
        assert_eq!(encode_key(Key::Char('c'), Mods::CTRL, false), vec![3]);
        assert_eq!(encode_key(Key::Char('['), Mods::CTRL, false), vec![0x1b]);
        assert_eq!(encode_key(Key::Char('x'), Mods::ALT, false), b"\x1bx");
        assert_eq!(
            encode_key(Key::Char('é'), Mods::NONE, false),
            "é".as_bytes()
        );
    }

    #[test]
    fn specials() {
        assert_eq!(encode_key(Key::Enter, Mods::NONE, false), b"\r");
        assert_eq!(encode_key(Key::Backspace, Mods::NONE, false), vec![0x7f]);
        assert_eq!(encode_key(Key::Tab, Mods::NONE, false), b"\t");
        assert_eq!(encode_key(Key::Esc, Mods::NONE, false), vec![0x1b]);
        assert_eq!(encode_key(Key::Delete, Mods::NONE, false), b"\x1b[3~");
        assert_eq!(encode_key(Key::PageUp, Mods::NONE, false), b"\x1b[5~");
        assert_eq!(encode_key(Key::F(1), Mods::NONE, false), b"\x1bOP");
        assert_eq!(encode_key(Key::F(5), Mods::NONE, false), b"\x1b[15~");
    }

    #[test]
    fn cursor_modes() {
        assert_eq!(encode_key(Key::Up, Mods::NONE, false), b"\x1b[A");
        assert_eq!(encode_key(Key::Up, Mods::NONE, true), b"\x1bOA");
        assert_eq!(encode_key(Key::Home, Mods::NONE, true), b"\x1bOH");
        assert_eq!(encode_key(Key::Right, Mods::CTRL, true), b"\x1b[1;5C");
    }

    fn tk(code: u16, ch: Option<char>, f: impl FnOnce(&mut rosie_app::Mods)) -> TypedKey {
        let mut mods = rosie_app::Mods::default();
        f(&mut mods);
        TypedKey {
            code,
            down: true,
            repeat: false,
            mods,
            ch,
            time_ms: 0,
        }
    }

    fn bytes(code: u16, ch: Option<char>, f: impl FnOnce(&mut rosie_app::Mods)) -> Vec<u8> {
        typed_bytes(&tk(code, ch, f), false).unwrap_or_default()
    }

    #[test]
    fn hardware_printable_and_specials() {
        assert_eq!(bytes(30, Some('a'), |_| {}), b"a");
        assert_eq!(bytes(30, Some('A'), |m| m.shift = true), b"A");
        assert_eq!(bytes(3, Some('@'), |m| m.shift = true), b"@");
        assert_eq!(bytes(18, Some('\u{e9}'), |_| {}), "\u{e9}".as_bytes());
        assert_eq!(bytes(28, None, |_| {}), b"\r");
        assert_eq!(bytes(96, None, |_| {}), b"\r");
        assert_eq!(bytes(14, None, |_| {}), vec![0x7f]);
        assert_eq!(bytes(15, None, |_| {}), b"\t");
        assert_eq!(bytes(15, None, |m| m.shift = true), b"\x1b[Z");
        assert_eq!(bytes(1, None, |_| {}), vec![0x1b]);
        assert_eq!(bytes(57, Some(' '), |_| {}), b" ");
    }

    #[test]
    fn hardware_navigation_keys() {
        assert_eq!(bytes(103, None, |_| {}), b"\x1b[A");
        assert_eq!(bytes(108, None, |_| {}), b"\x1b[B");
        assert_eq!(bytes(106, None, |_| {}), b"\x1b[C");
        assert_eq!(bytes(105, None, |_| {}), b"\x1b[D");
        assert_eq!(
            typed_bytes(&tk(103, None, |_| {}), true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(bytes(102, None, |_| {}), b"\x1b[H");
        assert_eq!(bytes(107, None, |_| {}), b"\x1b[F");
        assert_eq!(bytes(104, None, |_| {}), b"\x1b[5~");
        assert_eq!(bytes(109, None, |_| {}), b"\x1b[6~");
        assert_eq!(bytes(110, None, |_| {}), b"\x1b[2~");
        assert_eq!(bytes(111, None, |_| {}), b"\x1b[3~");
        assert_eq!(bytes(106, None, |m| m.ctrl = true), b"\x1b[1;5C");
    }

    #[test]
    fn hardware_function_keys() {
        assert_eq!(bytes(59, None, |_| {}), b"\x1bOP");
        assert_eq!(bytes(62, None, |_| {}), b"\x1bOS");
        assert_eq!(bytes(63, None, |_| {}), b"\x1b[15~");
        assert_eq!(bytes(68, None, |_| {}), b"\x1b[21~");
        assert_eq!(bytes(87, None, |_| {}), b"\x1b[23~");
        assert_eq!(bytes(88, None, |_| {}), b"\x1b[24~");
    }

    #[test]
    fn hardware_ctrl_and_alt() {
        // The platform gives no ch for letters while Ctrl or Alt is held.
        assert_eq!(bytes(46, None, |m| m.ctrl = true), vec![3]); // Ctrl+C
        assert_eq!(bytes(32, None, |m| m.ctrl = true), vec![4]); // Ctrl+D
        assert_eq!(bytes(44, None, |m| m.ctrl = true), vec![0x1a]); // Ctrl+Z
        assert_eq!(
            bytes(30, None, |m| {
                m.ctrl = true;
                m.shift = true
            }),
            vec![1]
        );
        assert_eq!(bytes(57, None, |m| m.ctrl = true), vec![0]);
        assert_eq!(bytes(3, Some('2'), |m| m.ctrl = true), vec![0]);
        assert_eq!(bytes(26, None, |m| m.ctrl = true), vec![0x1b]);
        assert_eq!(bytes(43, None, |m| m.ctrl = true), vec![0x1c]);
        assert_eq!(bytes(27, None, |m| m.ctrl = true), vec![0x1d]);
        assert_eq!(
            bytes(7, None, |m| {
                m.ctrl = true;
                m.shift = true
            }),
            vec![0x1e]
        );
        assert_eq!(
            bytes(12, None, |m| {
                m.ctrl = true;
                m.shift = true
            }),
            vec![0x1f]
        );
        assert_eq!(bytes(45, None, |m| m.alt = true), b"\x1bx");
        assert_eq!(
            bytes(45, None, |m| {
                m.alt = true;
                m.ctrl = true
            }),
            b"\x1b\x18"
        );
        assert_eq!(bytes(14, None, |m| m.alt = true), b"\x1b\x7f");
    }

    #[test]
    fn hardware_ignored_keys() {
        let mut up = tk(30, Some('a'), |_| {});
        up.down = false;
        assert_eq!(typed_bytes(&up, false), None);
        assert_eq!(typed_bytes(&tk(42, None, |m| m.shift = true), false), None); // Shift
        assert_eq!(typed_bytes(&tk(29, None, |m| m.ctrl = true), false), None); // Ctrl
        assert_eq!(typed_bytes(&tk(58, None, |_| {}), false), None); // Caps Lock
                                                                     // Repeat is just another down.
        let mut r = tk(30, Some('a'), |_| {});
        r.repeat = true;
        assert_eq!(typed_bytes(&r, false).unwrap(), b"a");
    }

    #[test]
    fn paste() {
        assert_eq!(encode_paste("a\nb", false), b"a\rb");
        assert_eq!(encode_paste("x", true), b"\x1b[200~x\x1b[201~");
    }
}
