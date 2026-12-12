//! OPDS for Rosie: browse book catalogs and download from them. Core (UI-free, unit-tested):
//! `xml` (forgiving XML and HTML tokenizer), `text` (character sets), `url`, `opds` (OPDS 1.x
//! and 2.0 feeds, search), `net` (HTTP transport), `worker` (background jobs), `store` (the
//! catalogs and downloads kept), `directory` (well-known public catalogs).

pub mod directory;
pub mod net;
pub mod opds;
pub mod store;
pub mod text;
pub mod ui;
pub mod url;
pub mod worker;
pub mod xml;
