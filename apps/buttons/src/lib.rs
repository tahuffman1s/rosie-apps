//! buttons: button remapper core (no UI). Keymap model, keymap.toml parsing and
//! writing, and a press resolver / test-view model. See docs/keymap.md.
//! `app` is the Rosie UI layer; everything else is UI-free.

pub mod app;
pub mod format;
pub mod keymap;
pub mod press;

pub use format::{load, parse, save, serialize, write_atomic, ParseError, Parsed};
pub use keymap::*;
pub use press::{Output, RawKey, Resolver, TestLine, TestView};

/// Where Rosie reads the keymap on eros.
pub const KEYMAP_PATH: &str = "/mnt/ext1/eros/keymap.toml";

#[cfg(test)]
mod tests;
