//! terminal: core logic (no UI).
//!
//! - [`Terminal`]: byte stream in (vte parser), [`Screen`] model out.
//! - [`Screen`]: cell grid, cursor, scroll region, alt screen, scrollback, damage tracking.
//! - [`keys`]: on-screen keyboard events to byte sequences.
//! - [`pty`]: pty + child process, and [`Session`] gluing it to a [`Terminal`].

pub mod app;
pub mod keys;
pub mod pty;
pub mod screen;

pub use keys::{encode_key, encode_paste, Key, Mods};
pub use pty::{Pty, PtyRead, Session};
pub use screen::{Attr, Cell, Damage, Rect, Screen};

/// Compute (cols, rows) from a pixel area and a cell size; at least 1x1.
pub fn grid_size(px_w: u32, px_h: u32, cell_w: u32, cell_h: u32) -> (u16, u16) {
    let cols = (px_w / cell_w.max(1)).clamp(1, u16::MAX as u32) as u16;
    let rows = (px_h / cell_h.max(1)).clamp(1, u16::MAX as u32) as u16;
    (cols, rows)
}

/// A parser plus the screen it drives.
pub struct Terminal {
    parser: vte::Parser,
    pub screen: Screen,
}

impl Terminal {
    pub fn new(cols: u16, rows: u16, scrollback_limit: usize) -> Self {
        Terminal {
            parser: vte::Parser::new(),
            screen: Screen::new(cols, rows, scrollback_limit),
        }
    }

    /// Feed bytes received from the child.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.screen, bytes);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.screen.resize(cols, rows);
    }
}
