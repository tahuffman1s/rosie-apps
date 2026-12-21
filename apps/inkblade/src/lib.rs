//! Inkblade: a 3D sword-fighting game made for an e-ink reader.
//!
//! The rules are in `world`, the islands in `isle`, the look in `scene` and `raster`, what
//! goes to the panel when in `pace`, the buttons in `pad` and the app's loop in `run`.

pub mod bot;
mod font;
pub mod isle;
pub mod math;
pub mod pace;
pub mod pad;
pub mod raster;
pub mod run;
pub mod scene;
pub mod store;
pub mod text;
pub mod world;
