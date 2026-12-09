# Buttons (eros.buttons)

Remap the page, home, menu, back, enter and power keys, per context (reading /
elsewhere) and press kind (short, long, double), and test what each press does.

## Controls

- Main: Reading / Elsewhere switch, one row per key (tap to edit it), Settings, Test
  keys, Reset (defaults, not saved until Save), Save.
- Key screen: three rows (short, long, double); tap one to pick an action from a paged
  list (page keys flip pages there).
- Settings: long-press time (300 to 1500 ms), double-press window (off, 200 to 600 ms).
- Test keys: press any hardware key, including Home and Power (both are captured here);
  shows the logical key, press kind (short, long, double) and the action it would run. Exit with the on-screen
  button or the X.
- Home or the X goes up one level; leaving the main screen with unsaved changes asks
  first.

## Files

- Reads and writes `/mnt/ext1/eros/keymap.toml` (under `$ROSIE_SIM_ROOT/eros/` in the
  sim). Format: `docs/keymap.md` (a proposal to Rosie's maintainer; Rosie does not read
  it yet). A broken file is shown as a warning and defaults are used.

## Key table

Page back = KEY_PAGEDOWN 109 (also 115, 402), page forward = KEY_PAGEUP 104 (also 403),
home = 114 (lradc; also 102), menu 139, back 158, enter 28, power 116; as in
`rosie-platform/src/eros/input.rs`.

## Screenshots

`docs/screenshots/buttons-{main,key,picker,settings,test,test-long-double}.png`; scripts in `sim/`.

## Status

Core logic (`keymap`, `format`, `press`) and the UI (`app`) are done; 22 tests.

The test view is driven by `RosieApp::key_event` (down and up with timestamps) plus a
50 ms `tick` while it is open, so long and double presses are detected for real; Home and
Power are captured there. The sim script `key` step is a 50 ms tap, so long presses are
shown by `tests/flow.rs::test_view_detects_long_and_double` (screenshot
`buttons-test-long-double.png`, written when `BUTTONS_SHOT=<png>` is set).

## Design notes

`rosie_buttons::{keymap, format, press}` are UI-free; `app` holds the Rosie UI;
`code_for` maps a platform `Key` to a synthetic evdev code. `cargo run -p rosie-buttons
--example make_icon` (in apps/buttons) rebuilds icon.png.
