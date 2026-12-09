//! files: core logic of the file manager (no UI, no rendering).
//!
//! * [`roots`]: configurable storage roots, confinement, free/total space.
//! * [`listing`]: directory listing, sorting, sizes, human-readable formatting.
//! * [`classify`]: book/image/text/other classification and the [`Opener`] trait.
//! * [`op`]: planned operations (copy/move/rename/delete/mkdir): plan, describe, execute.
//! * [`clipboard`]: cut/copy then paste.
//! * [`ui`]: the Rosie app on top of the above (the only module using the SDK).

pub mod classify;
pub mod clipboard;
pub mod listing;
pub mod op;
pub mod roots;
pub mod ui;

pub use classify::{classify, rosie_format_ext, FileClass, OpenError, Opener};
pub use clipboard::{ClipMode, Clipboard};
pub use listing::{dir_size, human_size, list_dir, Entry, EntryKind, SortKey, SortSpec};
pub use op::{
    CancelToken, Conflict, ConflictPolicy, Operation, Plan, PlanError, PlanItem, Progress, Report,
};
pub use roots::{space, Root, Roots, Space};
