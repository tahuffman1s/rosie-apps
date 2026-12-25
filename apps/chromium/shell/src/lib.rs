//! The app around Chromium's engine.
//!
//! The engine (`headless_shell`, built by `../build.sh` from upstream's source) lays out,
//! runs and draws pages. This program is what Rosie starts: it unpacks and starts the
//! engine, takes its picture ([`screen`]), puts it on the panel with Tusche
//! ([`paper`]), talks to it over the DevTools
//! protocol on a pipe ([`engine`], [`page`]) and draws everything around the page with
//! Rosie's widgets ([`ui`]).

pub mod address;
pub mod bookmarks;
pub mod engine;
pub mod page;
pub mod paper;
pub mod screen;
pub mod settings;
pub mod ui;
pub mod unpack;
