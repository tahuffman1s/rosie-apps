# Notes

Plain-text and Markdown notes with search and an on-screen-keyboard editor, for Rosie on eros.

## Status

Core logic (46 unit tests) and the Rosie UI (4 sim flow tests in `tests/flow.rs`) are done.
`app.toml`: id `eros.notes`, exec `bin/notes`, permissions none. The armv7 musl build is static.

## Controls

- List: Recent / A-Z toggle (remembered in `ROSIE_APP_DATA/sort`), search, + for a new note, tap
  a note to open; page keys or swipes page the list; X exits.
- Editor: tap text to place the cursor (opens the keyboard, which has left/right cursor keys); Undo, Redo, up/down buttons, More
  (Save, Rename, Delete with confirmation); keyboard Hide key; page keys scroll by a page.
  X, Back, Home and Power save first. A new note starts as `# ` and is only created on disk
  (named from its first line) once something is typed.
- Search: type on the keyboard, hits show title and `line N: snippet`; a tap opens the note at
  that line.
- Selection exists in the core but has no UI yet.

Notes dir: `$EROS_NOTES_DIR`, else `$ROSIE_SIM_ROOT/notes` in the sim, else `$ROSIE_BOOKS/notes`
(`/mnt/ext1/notes`).

## Screenshots

`docs/screenshots/notes-{list,edit,search,delete-confirm}.png`, from `sim/*.txt` with sample
data from `sim/make-sample.sh DIR` (`ROSIE_SIM_ROOT=DIR`)..

Build against the local Rosie SDK (cursor keys, `apply_at`, `text_field.cursor`) until its git pin moves.

## Files

Reads and writes `.md` and `.txt` files under the notes dir (device default
`/mnt/ext1/notes/`, `DEFAULT_NOTES_DIR`; subfolders optional, depth 8). Hidden files are ignored.
Saves are atomic (`.name.tmp`, fsync, rename).

## Modules

- `store`: `NoteStore::{list(Sort::Modified|Title), read, create, save, rename, delete, folders}`.
  Paths are relative with '/'; `..`, absolute and hidden components are rejected. Title is the
  first non-blank line minus `#`/`>` markers (stem as fallback). `safe_filename`, unique names
  ("a.md", "a 2.md").
- `search`: `search(&store, query, per_note) -> Vec<SearchHit{path,title,matches[line,col,snippet]}>`,
  case-insensitive.
- `buffer`: `Buffer` text model with cursor, selection (`extend` flag on moves), char/word/line
  moves, insert/delete, coalescing undo/redo, modified tracking.
- `wrap`: `Layout::new(chars, width, &measure)` soft wrap; `pos_to_visual`, `visual_to_pos`,
  `visual_x_to_pos`, `pos_x`.
- `editor`: `Editor` = Buffer + Layout + viewport. The UI supplies the width, row count and a
  `Box<dyn Fn(char) -> f32>` from its font.
- `markdown`: `LineKind` (Heading(n), ListItem, Quote, CodeFence, CodeBlock, Paragraph, Blank).

## UI layer notes

Loop: apply action on `Editor` (`insert_char`, `move_*`, `page`, `tap(row, x)`, `undo`...), then
`take_dirty()` gives on-screen row indices to repaint (partial e-ink refresh; an empty vec means
no refresh), and `row(i)`/`view()` give text, `LineKind`, cursor column and selection range per
row. Call `set_width`/`set_measure`/`set_viewport_rows` on layout or font changes (forces a
full redraw). Save with `store.save(path, &editor.text())` then `editor.mark_saved()`.
Cursor x for drawing: `layout().pos_x(...)` or measure the row text up to `cursor_col`.

Icon: `cargo run -p rosie-notes --example gen_icon`.
