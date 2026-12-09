//! Keyboard input to terminal byte sequences.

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
    pub const NONE: Mods = Mods { ctrl: false, alt: false, shift: false };
    pub const CTRL: Mods = Mods { ctrl: true, alt: false, shift: false };
    pub const ALT: Mods = Mods { ctrl: false, alt: true, shift: false };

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
        assert_eq!(encode_key(Key::Char('é'), Mods::NONE, false), "é".as_bytes());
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

    #[test]
    fn paste() {
        assert_eq!(encode_paste("a\nb", false), b"a\rb");
        assert_eq!(encode_paste("x", true), b"\x1b[200~x\x1b[201~");
    }
}
