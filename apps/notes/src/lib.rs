//! notes: core logic (no UI). Store, search, editor buffer, wrapping, viewport, markdown.

pub mod buffer;
pub mod editor;
pub mod markdown;
pub mod search;
pub mod store;
pub mod ui;
pub mod wrap;

pub use buffer::Buffer;
pub use editor::Editor;
pub use markdown::{classify_document, classify_line, LineKind};
pub use search::{search, Match, SearchHit};
pub use store::{NoteInfo, NoteStore, Sort, StoreError};
pub use wrap::{Layout, VisualLine};

/// Default notes directory on the device.
pub const DEFAULT_NOTES_DIR: &str = "/mnt/ext1/notes";
