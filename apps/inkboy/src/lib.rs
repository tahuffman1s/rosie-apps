//! Inkboy: Game Boy and Game Boy Color games on an e-ink reader.
//!
//! This crate is the front end: the console on the screen, its shelf, menus and saves, and
//! how pictures reach the panel. The consoles themselves are cores of their own crates,
//! played through [`machine::Machine`]: `inkboy-gb` for the Game Boy and Game Boy Color.

pub mod art;
pub mod cheats;
pub mod cheevo;
pub mod keys;
pub mod retro;
pub mod console;
/// The Game Boy and Game Boy Color core.
pub use inkboy_gb as core;
pub mod machine;
pub mod meta;
mod font;
pub mod lcd;
pub mod pad;
pub mod phone;
pub mod pixel;
pub mod play;
pub mod popup;
pub mod practice;
pub mod shelf;
pub mod ui;
