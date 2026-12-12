//! MTG companion for Rosie: life counter, dice, Scryfall card lookup.
//! `game`, `dice` and `scryfall` are UI-free; `net` is the HTTPS worker; `ui` the screens.

pub mod collection;
pub mod dice;
pub mod game;
pub mod glossary;
pub mod net;
pub mod scryfall;
pub mod ui;
