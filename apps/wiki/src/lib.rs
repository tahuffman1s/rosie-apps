//! Offline Wikipedia for Rosie. Core (UI-free, unit-tested): `zim` (the archive reader),
//! `zimw` (writes small archives for tests and demos), `markup` (forgiving tokenizer),
//! `html` (a wiki page to a document), `doc` (the document: blocks, styled text, links),
//! `picture` (pictures to grey), `store` (settings, history, the files), `catalog` (what Kiwix
//! offers), `net` (HTTP transport), `worker` (background jobs: the list, downloads).

pub mod catalog;
pub mod doc;
pub mod html;
pub mod markup;
pub mod net;
pub mod picture;
pub mod store;
pub mod ui;
pub mod worker;
pub mod zim;
pub mod zimw;
