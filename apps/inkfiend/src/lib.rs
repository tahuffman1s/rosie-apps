//! Inkfiend: the Doom engine (doomgeneric, in `doom/`) on an e-ink reader, playing the
//! player's own WAD files.
//!
//! The engine draws its 320 by 200 picture as it always has; this crate turns it into dots
//! of the panel (`dots`), decides which of them go out when (`pace`), and gives the game
//! buttons to hold on the screen (`pad`).

pub mod dots;
pub mod engine;
mod font;
pub mod pace;
pub mod pad;
pub mod run;
pub mod text;
pub mod wads;
