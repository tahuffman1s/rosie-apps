# Terminal (rosie-terminal)

A VT100/xterm terminal for e-ink running `/bin/sh` (enough for busybox `vi`, `less`, `top`).

## Status

Core logic and Rosie UI done (`src/app.rs`, binary `terminal`, id `eros.terminal`, no permissions).

## Controls

- Tap the on-screen keyboard (Rosie's keyboard widget); the row above it sends Esc, Tab, Ctrl
  (sticky for the next key) and the arrows. Chevron key or "Keyboard" hides/shows it (the
  grid grows when hidden).
- A-/A+ change the font size (7-12 pt), which recomputes cols/rows and resizes the pty.
- Refresh: GC16 full refresh. A full refresh is also forced every 40 redraws and when the
  screen model asks for one (alt screen switch, resize, clear).
- Page keys scroll the scrollback (page back = older); typing returns to the live screen.
  Hardware Enter = Enter, Back = Esc. Home or the X button exits; so does the shell exiting.

## Files

Reads/writes none. Spawns `/bin/sh` with `TERM=xterm`. `EROS_TERM_CMD` (sim/tests) runs
`sh -c <cmd>` instead.

## Screenshots (sim, scripts in `sim/`)

`docs/screenshots/terminal-ls.png`, `terminal-scrollback.png`, `terminal-font.png`.

## Modules

- `screen::Screen` implements `vte::Perform`: cell grid (bold/inverse/underline; colours are
  parsed and dropped), cursor, deferred wrap, scroll region, origin mode, alt screen
  (47/1047/1049), tabs, ICH/DCH/IL/DL/ECH/SU/SD/REP, DEC line drawing, scrollback with limit,
  `resize`, status replies (`take_responses`), bell, title (OSC 0/2).
- `Terminal`: `feed(bytes)` + `resize`. `grid_size(px_w, px_h, cell_w, cell_h)` -> (cols, rows).
- `keys`: `encode_key(key, mods, screen.app_cursor())`, `encode_paste(text, screen.bracketed_paste())`.
- `pty::Pty`: spawn (posix_openpt/fork/execve), nonblocking `read` -> `PtyRead`, `write_all`,
  `resize` (TIOCSWINSZ), `try_wait`, `fd()` for poll. `pty::Session` ties Pty and Terminal:
  `pump()` reads, feeds, and writes replies back.

## UI design notes

- Cells use JetBrains Mono NL (`Family::Mono`); the cell size comes from measuring the font
  (`cell_size`). Each non-blank cell costs one text draw.
- The keyboard has `cursor_keys(true)`: its Left/Right send arrow sequences; the control row
  keeps Esc, Tab, Ctrl and all four arrows.
- `tick` (100 ms) pumps the pty; after a keypress the app waits up to 120 ms for the echo so
  it lands in the same refresh. No damage on a tick means `Flow::Stay`.
- Content updates use `Change::Content` (the SDK planner diffs the frame into partial
  refreshes); damage `full` becomes `Change::Screen` plus a requested full refresh.
- Wide (CJK) characters are treated as one cell; colours are dropped.
