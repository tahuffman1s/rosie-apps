//! Tusche: a low-level graphics API for e-ink.
//!
//! An e-ink panel is slow to turn a dot (about an eighth of a second), quick only in black
//! and white, and takes a limited number of updates at once. Tusche is the layer between a
//! program that draws moving pictures and such a panel. It treats **every dot that turns as
//! a cost** and is made of parts that can be used alone:
//!
//! - [`pattern`]: greys as black and white dots, by a pattern fixed to the screen, so that
//!   what stands still in the picture is the same dots every time.
//! - [`mod@paint`]: a picture of greys scaled onto the panel's dots through a pattern.
//! - [`surface`]: the same, kept between pictures: which tiles changed, and whether a dot
//!   really turned (a grey that hardly moved keeps its dots).
//! - [`canvas`]: a screen to draw on with shapes and text, which knows the tiles in which a
//!   dot really changed; [`font`] and [`text`] for its letters, and [`face`] for fonts read
//!   from files (BDF, PSF, TrueType).
//! - [`tiles`]: the picture cut into tiles, and changed tiles as few rectangles.
//! - [`pace`]: which tiles go to the panel when, never more than it takes.
//! - [`present`]: the loop that joins them: what is due is drawn, gathered into
//!   rectangles and given to the panel, and what the panel refuses is sent again.
//! - [`sim`]: a panel made of numbers, which shows what an e-ink screen would and
//!   counts what it had to do, for tests and measurements without a device.
//! - [`panel`]: what a panel is to Tusche: a small trait and a description of its limits.
//!
//! Nothing here knows a device: buffers are plain bytes (0 black .. 255 white), time is
//! passed in, and the panel is a trait. The crate has no dependencies unless a feature that
//! needs one is asked for (`embedded-graphics`, `truetype`, `gzip`). Without the feature
//! `std` (it is on unless turned off) the crate needs only `alloc`: everything but
//! outline fonts, packed fonts and the making of blue noise.

#![cfg_attr(not(feature = "std"), no_std)]
// Plain remainders and indexed loops read as the arithmetic they are.
#![allow(
    unknown_lints,
    clippy::manual_is_multiple_of,
    clippy::needless_range_loop
)]

extern crate alloc;

/// What the standard prelude brings, for building without the standard library.
pub(crate) mod prelude {
    pub use alloc::string::{String, ToString};
    pub use alloc::vec::Vec;
    pub use alloc::{format, vec};
}

pub mod canvas;
#[cfg(feature = "embedded-graphics")]
pub mod eg;
pub mod face;
pub mod font;
pub mod pace;
pub mod paint;
pub mod panel;
pub mod pattern;
pub mod present;
pub mod sim;
pub mod surface;
pub mod text;
pub mod tiles;

pub use canvas::{Canvas, Ink, Style};
pub use face::{Face, FontError};
pub use font::Font;
pub use pace::{Leave, Out, Pace, Sender};
pub use paint::{paint, paint_levels, Target, View};
pub use panel::{Frame, Full, Mode, Panel, Profile, Recorder, Rect, Update};
pub use pattern::Pattern;
pub use present::Presenter;
pub use sim::SimPanel;
pub use surface::Surface;
pub use tiles::{Cells, Grid, Join};
