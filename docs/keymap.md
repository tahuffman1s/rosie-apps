# keymap.toml (proposal)

**Status: proposal to Rosie's maintainer.** Nothing here is implemented in Rosie yet.
The `rosie-buttons` crate (apps/buttons) implements this format (parse, validate,
serialize, press resolution) so Rosie can either depend on it or port the rules.

File: `/mnt/ext1/eros/keymap.toml`. Rosie reads it at start-up and when the Buttons app
exits. Missing file means defaults.

## Format

A small TOML subset: `# comments`, `[sections]`, `key = "string"` or `key = integer`.
No arrays, inline tables or multi-line strings.

```toml
version = 1                 # required; schema version

[settings]
long_press_ms = 600         # 200..3000, default 600
double_press_ms = 0         # 0 = off, else 100..1000

[reader]                    # while reading a book
<key>.<press> = "<action>"

[ui]                        # library, menus, everywhere else
<key>.<press> = "<action>"
```

Every binding is optional. A binding that is absent keeps its default; to disable one,
bind it to `"none"`. The Buttons app writes every binding explicitly.

### Keys

| name           | evdev codes (eros)        | Rosie `Key`   |
|----------------|---------------------------|---------------|
| `page_back`    | 109 (KEY_PAGEDOWN), 115, 402 | `PageBack`    |
| `page_forward` | 104 (KEY_PAGEUP), 403     | `PageForward` |
| `home`         | 114 (lradc), 102          | `Home`        |
| `menu`         | 139                       | `Menu`        |
| `back`         | 158                       | `Back`        |
| `enter`        | 28                        | `Enter`       |
| `power`        | 116                       | `Power`       |

Key names are stable; the code lists follow `rosie-platform/src/eros/input.rs` (page back is KEY_PAGEDOWN 109 and page forward KEY_PAGEUP 104 on the real PB970, home is 114 from the lradc). Codes not in
the table are not remappable.

### Press kinds

- `short`: released before `long_press_ms`.
- `long`: held for `long_press_ms`. Fires at the threshold while still held; the
  release then does nothing.
- `double`: second press begins within `double_press_ms` of the first release. Only
  active when `double_press_ms > 0` and a `double` action other than `none` is bound for
  that key in the current context. In that case the `short` action of that key is
  delayed by `double_press_ms` so it can be told apart.

### Actions

| action              | meaning                                  |
|---------------------|------------------------------------------|
| `none`              | do nothing                               |
| `next_page`         | next page (reader) / next list page (ui) |
| `prev_page`         | previous page / list page                |
| `next_chapter`      | next chapter (ui: same as `next_page`)   |
| `prev_chapter`      | previous chapter (ui: `prev_page`)       |
| `home`              | go to the home screen                    |
| `menu`              | open the reader or screen menu           |
| `back`              | go back one level                        |
| `select`            | activate the focused item                |
| `toggle_frontlight` | frontlight on/off                        |
| `refresh_screen`    | full e-ink refresh                       |
| `sleep`             | suspend the device                       |
| `open_library`      | jump to the library                      |

### Contexts

`[reader]` applies while a book is open and reading; `[ui]` everywhere else. A key not
mentioned in a context uses the default for that context. Apps launched by Rosie get
raw keys and are not affected.

### Defaults (current Rosie behaviour)

In both contexts: `page_back.short = "prev_page"`, `page_forward.short = "next_page"`,
`home.short = "home"`, `menu.short = "menu"`, `back.short = "back"`,
`enter.short = "select"`, `power.short = "sleep"`. All `long` and `double` bindings are
`"none"`. (Maintainer: adjust to the real current behaviour if it differs; the
defaults live in `Keymap::defaults()`.)

## Rules

- `version` is required. A version newer than Rosie understands is an error.
- Syntax errors, wrong value types, duplicate keys in a section and out-of-range
  settings are errors: the whole file is rejected, Rosie logs the message (with line
  number) and runs with defaults. The Buttons app shows the same message.
- Unknown sections, keys, press kinds, settings and action names are ignored and logged
  as warnings (`line N: unknown action "fly" for home.long ignored`). The binding keeps
  its default. This lets newer files work on older Rosie.
- Rosie rewrites the file only through atomic replace (temp file, fsync, rename), so a
  power loss leaves the old or the new file, never a partial one.

## Example

```toml
# Rosie button map.
version = 1

[settings]
long_press_ms = 500
double_press_ms = 300

[reader]
page_forward.long = "next_chapter"
page_back.long = "prev_chapter"
home.double = "toggle_frontlight"
power.long = "refresh_screen"

[ui]
power.short = "none"      # only the long press sleeps here
power.long = "sleep"
```

## Test view

The Buttons app has a "press a key to test" screen: feed raw `(code, down, time)`
events (and call `tick` with the time while waiting, so a long press shows while the key is still held), show the logical key, press kind and the action it would run in the chosen
context (`TestView`, `Resolver` in the crate).
