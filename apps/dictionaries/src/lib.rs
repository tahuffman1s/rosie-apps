//! Dictionaries app core: a catalogue of freely licensed dictionaries, verified resumable
//! downloads, streamed unpacking into StarDict, and install/remove under the reader's
//! dictionaries folder (`<books>/dictionaries/<id>/`). The UI is in `app.rs`.

pub mod app;
pub mod archive;
pub mod catalog;
pub mod demo;
pub mod download;
pub mod install;
pub mod lang;
pub mod net;
pub mod refresh;
pub mod unpack;

#[cfg(test)]
pub(crate) mod testutil;
