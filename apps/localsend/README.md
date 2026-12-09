# localsend

Send and receive files with other LocalSend devices (official apps) over Wi-Fi, protocol v2.
Pure Rust, static: rustls (ring provider), rcgen for the self-signed certificate, std threads.

Status: core logic and Rosie UI done (`src/app.rs`, binary `localsend`); not yet tried on the device or against
the official apps. Protocol field names, endpoints and status codes were checked against the raw v2.2 README.

## Using it

- Home: Receive on/off toggle, device name ("eros"), own address, PIN for incoming files (tap to edit with
  the on-screen keyboard; empty = none), recent transfers, "Send files".
- An incoming offer takes over the screen (sender, file count and sizes, paged list): Accept or Decline.
  The sender waits up to 2 minutes; no answer declines.
- Send: "Send files" -> nearby devices (Refresh re-announces) -> pick a device -> paged file picker starting at
  the books root (folders first, tap a file to select, ".." goes up) -> "Send N files" -> progress with Cancel.
  If the receiver wants a PIN the keyboard screen asks for it and retries.
- Keys: page keys turn pages, Back goes back (exits from Home), Home exits.

## Files

- Received books (by extension, see `sanitize::BOOK_EXTENSIONS`) go to `<ROSIE_BOOKS>/LocalSend/`, everything
  else to `<ROSIE_BOOKS>/Downloads/`. Existing names are never overwritten (`name (1).ext`).
- `ROSIE_APP_DATA`: `cert.pem`, `key.pem` (identity, created on first start), `settings.json` (receive, PIN).

## Screenshots

Run with `LOCALSEND_DEMO=<scene>` (home, offer, nearby, picker, progress, done): seeded data, no networking.
Scripts in `sim/`. Images in `docs/screenshots/`: `localsend-home.png`, `-offer.png`, `-nearby.png`,
`-picker.png`, `-progress.png`, `-pin.png`.

Sim note: a script that starts with `wait` ends before its taps run; start with the first tap.


## Modules

- `model`: wire JSON (`DeviceInfo`, `FileMeta`, `PrepareUploadRequest/Response`).
- `identity`: `Identity::load_or_create(dir)` keeps `cert.pem`/`key.pem`; fingerprint = sha256 of cert DER (hex).
- `server`: `Server::start(Config, &Identity, State, Decider)`. HTTPS on port 53317 (0 = random for tests).
  Endpoints: `/register`, `/info`, `/prepare-upload` (optional `?pin=`, 5 wrong PINs per IP -> 429),
  `/upload` (streamed to a `.part` file, sha256 checked, renamed, never overwrites), `/cancel`.
  One session at a time (409 otherwise; a session idle 5 min is dropped).
- `discovery`: `Discovery::start(own_info, State, port, interface)`: multicast 224.0.0.167 announce,
  answers announcements with `/register` (UDP reply fallback), `probe(ip)` for manual/legacy registration.
- `client`: `Client::prepare_send(peer, paths)` -> `SendJob`, `run_send(job, pin, cancel_flag)`
  (or `send_files`). Peer certificates are accepted only if their sha256 equals the discovered fingerprint.
- `sanitize`: `sanitize_file_name`, `is_book`, `unique_path`.
- `state`: `State` handle with `revision()`, `sessions()`, `peers()`; plain data for the UI.

## UI layer notes (as implemented)

- Poll `State::revision()`; redraw when it changes. A `Session` has `direction`, `status`
  (`WaitingForDecision`, `Active`, `Finished`, `Declined`, `Cancelled`, `Failed`), per-file
  `FileProgress { name, size, transferred, status, path }`, and `fraction()`.
- Incoming offers: use `server::channel_decider(timeout)`; it yields `PendingOffer { offer, reply }`.
  Show alias, files and sizes; reply with `Decision::AcceptAll / AcceptOnly(ids) / Decline`
  (no reply within the timeout declines). The server thread blocks meanwhile.
- Sending: list `State::peers()`, pick one, pick files (e.g. from the library), call `prepare_send` then
  `run_send` on a worker thread; set the `AtomicBool` to cancel. A PIN error (`Error::PinRequired`)
  means ask for the PIN and retry.
- Call `Discovery::announce()` on a "refresh" action.
- Config: `Config::new(library_dir, downloads_dir)`; alias "eros", type "mobile", optional `pin`.
  Suggested device paths: library `/mnt/ext1/books` (Rosie's books root is `/mnt/ext1`), downloads
  `/mnt/ext1/downloads`. Books are recognised by extension (epub, pdf, mobi, azw3, fb2, djvu, cbz, txt, ...).

## Files

Reads/writes: `cert.pem`, `key.pem` in the app data dir; received files in the library/downloads dirs.

## Not done

Download API (reverse transfer / web share), text-message offers (preview-only files), HTTP (non-TLS) mode
for receiving, multi-interface multicast join.

Regenerate the icon: `cargo test -p rosie-localsend --test icon -- --ignored`.
