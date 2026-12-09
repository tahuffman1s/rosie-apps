# Files

File manager for eros/Rosie: browse internal storage and the SD card; copy, move, rename,
delete, make folders; open books in Rosie.

Status: core logic and Rosie UI done (26 tests, armv7 static build). App id `eros.files`,
permissions `books-read`, `books-write`.

## Controls

- Roots screen: Internal storage and SD card with free/total space; tap to open.
- Listing: 9 rows per page; page keys or left/right swipes turn pages; Back key or the back
  arrow goes up (from a root, to the roots screen); Home or X exits.
- Tap a folder to enter, a file for details. Long-press a row, or tap "Select", for select
  mode: tap rows to toggle, then Copy, Cut, Rename (exactly one selected; on-screen keyboard)
  or Delete. "New folder" uses the keyboard too. After Copy/Cut, "Paste (n)" appears in any
  folder. "Name ^" cycles the sort (name, size, date; ascending/descending; folders first).
- Copy, move and delete show a confirmation (from `Plan::describe()`), with a Skip /
  Overwrite / Keep both choice if names clash, then a progress view with Cancel (Back key
  also cancels). Work runs on a thread; the screen refreshes on a 700 ms tick.

Screenshots (`docs/screenshots/`): [roots](../../docs/screenshots/files-roots.png),
[browse](../../docs/screenshots/files-browse.png), [select](../../docs/screenshots/files-select.png),
[copy confirm](../../docs/screenshots/files-copy-confirm.png),
[delete confirm](../../docs/screenshots/files-delete-confirm.png),
[progress](../../docs/screenshots/files-progress.png),
[rename](../../docs/screenshots/files-rename.png), [details](../../docs/screenshots/files-details.png).
Scripts in `sim/*.txt` (progress.txt needs a large file, e.g. a 1.2 GB sparse `books/Atlas.cbz`); run with `ROSIE_PLATFORM=sim ROSIE_SIM_ROOT=<dir with books/ and sd/>
ROSIE_SIM_SCRIPT=sim/browse.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-files`.

## Roots

Internal storage: `ROSIE_BOOKS` (the eMMC data partition, `/mnt/ext1` on eros). Other storage:
whatever `rosie_platform::storage::mounts()` reports besides it (SD card, USB drive), re-read
each time the roots screen shows; with none, the screen says so. Nothing mounts `/mnt/ext2` on
eros, so there is no such default. In the sim: `<ROSIE_SIM_ROOT>/books` and, if it exists,
`<ROSIE_SIM_ROOT>/sd`. The core `Roots` is just a list you build (`ui::internal_root`,
`ui::extra_roots`).
Nothing outside the roots can be read as a source, written, or deleted (`..` and symlinked
parents are resolved first); a root itself cannot be moved/renamed/deleted.

## Files

Reads and writes only what the user operates on. No config or state files.

## Core API (for the UI layer)

- `Roots`: `from_env()`, `available()`, `check(path)`, `parent(path)`; `space(path)` -> `Space`
  (total/free/available, `used_fraction()`).
- `list_dir(dir, SortSpec{key: Name|Size|Date, descending}, show_hidden)` -> `Vec<Entry>`
  (dirs always first, natural name order; `Entry.class`, `.size`, `.modified`);
  `dir_size`, `human_size`.
- `Plan::new(&roots, Operation::{Copy,Move,Rename,Delete,Mkdir}, ConflictPolicy::{Skip,Overwrite,Rename})`
  validates and measures without touching disk (`PlanError` for outside roots, into itself,
  bad name, exists, missing). `plan.describe()` gives confirmation lines; `plan.conflicts`,
  `total_bytes`, `total_files`. `plan.execute(&mut |&Progress| .., &CancelToken)` -> `Report`
  (per-file errors collected; cancel keeps finished work, removes the partial file).
- Moves use rename and fall back to copy+delete across filesystems (source kept on any
  copy failure). Directories merge; copying a file onto itself makes "name (2).ext".
- `Clipboard`: `set(Copy|Cut, paths)`, `paste(&roots, dest, policy)` -> `Plan`, then
  `finished(&report)` (a completed cut empties it).
- `classify(path)` -> Book/Image/Text/Other; `rosie_format_ext(path)` says whether Rosie can
  read it (mirrors `rosie-library`'s `Format::from_path`).

## Open in Rosie

The details screen of a Rosie-readable file (`rosie_format_ext`) has "Open in Rosie", which
calls `Ctx::open_in_reader(path)`: Rosie opens the book after this app exits.

## UI notes (original design)

Run `execute` on a worker thread, throttle progress redraws (e-ink; the callback fires per
64 KiB chunk), and share a `CancelToken` with the key handler. Plan on a confirmation screen
first; show conflicts and let the user pick the policy.

The icon is `icon.svg`.
