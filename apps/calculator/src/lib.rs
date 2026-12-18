//! Calculator for Rosie. `eval` (the parser), `format` (numbers for the screen), `calc` (what
//! the keys do to the expression) and `store` are UI-free; `ui` has the screens.

pub mod calc;
pub mod eval;
pub mod format;
pub mod store;
pub mod ui;
