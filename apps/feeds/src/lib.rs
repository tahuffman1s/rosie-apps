//! Feeds for Rosie: a feed reader. Core (UI-free, unit-tested): `markup` (forgiving XML and
//! HTML tokenizer), `text` (character sets), `date`, `url`, `feed` (RSS, Atom, JSON Feed),
//! `html` (HTML to text blocks, readable part of a page), `discover` (the feed discoverer),
//! `directory` (well-known feeds by topic, shipped with the app), `net` (HTTPS transport).

pub mod date;
pub mod directory;
pub mod discover;
pub mod feed;
pub mod html;
pub mod markup;
pub mod net;
pub mod opml;
pub mod store;
pub mod text;
pub mod url;
pub mod worker;
pub mod ui;
