# Calendar

Month, week, day and agenda calendar on plain iCalendar files and CalDAV accounts, with an event editor and
reminders. App id `eros.calendar`, version 0.3.0, permissions `wifi`, `network` (only used when a
CalDAV account is added; without one the app never touches the network).

## Controls

- Header X or Home: leave. Segments Month / Week / Day / Agenda switch the view; the arrows,
  page keys and swipes (left = next, right = previous) move by a month, a week or a day;
  Today jumps back.
- Tap a day in the month grid or the week list to open its day view. Month tiles show
  up to three dots (one per event) or a count.
- Day view: tap an event to edit it; Add event creates one on that day (the list is
  paged with the pager when it has more than six entries).
- Editor: tap Title, Location or Description for the on-screen keyboard (Next / Done on
  the enter key); tapping inside the text or the keyboard's arrow keys moves the cursor, so
  text can be edited mid-line. Steppers set date, month, start time (1 h / 15 min), length (30 min; days for
  all-day events). Repeat and Remind cycle through their choices on tap. Save, Delete
  (asks for confirmation; a repeating event is deleted entirely) and Cancel.
- Reminders: due alarms appear as black banners at the top ("Reminder: Call Mum
  (09:45)"); tap one to dismiss it. They are checked from `tick` (1 s after start, then every
  30 s) and on the first input.

## CalDAV (accounts)

- Cloud button next to the view switcher: Accounts screen. Per account: Sync now, Remove
  account (confirmation; local copies go, nothing is deleted on the server), its calendars
  with show/hide switch, mark, event count and a read-only tag; Months back (0-6) and Months
  ahead (1-24) steppers (kept in `$ROSIE_APP_DATA/settings`); Add account.
- Add account: server address or e-mail, user name, password (masked), "Allow plain http"
  (warns), Test connection, Add. iCloud, Fastmail, Nextcloud and most providers need an
  app-specific password; Google Calendar is not supported.
- Agenda: next 60 days from the cursor day, grouped by day; arrows move the start by a week,
  page keys and swipes turn the pages.
- Each calendar has a distinct mark (Local = black dot, then ring, square, open square,
  diamond, ...) in month tiles, week rows, day and agenda rows; names appear in the
  subtitles when a remote calendar is visible. The footer shows "Synced 10:42", "Syncing...",
  "Offline - 2 changes waiting" or the last error.
- Editor: a Calendar row (with accounts) picks Local or a writable calendar; changing it
  moves the event. Events of read-only calendars open a read-only detail.
- Local = the events folder, unchanged; conflict copies from sync appear there.
- Tests: `tests/ui_caldav.rs`, `tests/migration.rs`; renders: `sim/README.md`.

### Setting up an account

Type the server address (`https://cloud.example.com/remote.php/dav`, `https://caldav.fastmail.com/`)
or just your e-mail address, the user name and the password, then Test connection or Add.
From an e-mail address the app tries the known providers (iCloud: icloud.com, me.com,
mac.com; Fastmail) and otherwise `https://<domain>/.well-known/caldav` (RFC 6764). DNS SRV
records are not looked up; if discovery fails, type the full server URL. Then it follows
`current-user-principal` → `calendar-home-set` → the calendar collections (name, colour,
ctag, sync support, read-only, supported components; calendars that hold only tasks are
not listed).

| Provider / server | Expected | Notes |
|---|---|---|
| iCloud | should work | e-mail or `https://caldav.icloud.com/`; needs an app-specific password |
| Fastmail | should work | e-mail or `https://caldav.fastmail.com/`; needs an app password |
| Nextcloud / ownCloud | should work | `https://<host>/remote.php/dav`; app password needed when two-factor sign-in is on |
| Radicale | tested (3.9.3, end to end, over http with the switch on) | https works the same way |
| Baïkal, SOGo, Zimbra, Synology, mailbox.org, Posteo | should work | standard CalDAV + Basic auth; type the full URL if discovery fails |
| Google Calendar | does not work | Google requires OAuth sign-in; the app has none and says so (no fake support) |
| Exchange / Outlook.com | does not work | no CalDAV (Microsoft uses EWS/Graph) |

Only HTTP Basic authentication over HTTPS (TLS via rustls, Mozilla root certificates built
in). Plain `http://` is refused unless "Allow plain http" is on, with a warning. Clear
errors: wrong user name or password, address not found, not a CalDAV server, TLS failure,
"the clock is not set" (a certificate check fails when the device clock is before 2025),
no network.

### Sync

- Views draw from the local copies at once; sync runs on a background thread. Automatic
  sync when the app opens, a few seconds after an edit, and every 15 minutes while the app
  is open; Sync now on the Accounts screen. Hidden calendars are not synced.
- First sync: only events in the window (default 1 month back, 12 months ahead) are fetched
  (`calendar-query` with a time range, then `calendar-multiget` in batches of 50, smaller
  if the server objects). After that: `sync-collection` (RFC 6578) when the server supports
  it, else ctag + ETag comparison. An unchanged calendar costs one request.
- Edits on the device are saved locally at once and queued (`outbox.json`), also offline;
  they are sent in order on the next sync with `If-Match` / `If-None-Match`.
- Conflicts: the server wins. Your version is never dropped silently: it is saved as a new
  event "Conflict copy: <title>" in Local, with a note on which calendar and why (changed or
  deleted on the server, read-only calendar), and the app shows a notice.
- Timeouts (15 s connect, 60 s read), up to 3 retries with backoff (1, 2, 4 s) on timeouts,
  429 and 5xx, honouring Retry-After. Credentials are sent only to the server's own host or
  its domain (a `.well-known` redirect from `example.com` to `caldav.example.com` is
  followed), never over a redirect to `http://`.
- A repeating event is edited and deleted as a whole series; moving an event between
  calendars is create + delete (moving a repeating event to Local keeps only the series,
  not its single-instance changes).

### Credentials

The password is kept in `$ROSIE_APP_DATA/caldav/secrets/<account>.secret`, separate from
`accounts.json`, written with mode 0600 in a 0700 folder, never logged, never put in a URL
(a `user:pass@` in the address is refused/split off) and not kept in memory after the Add
account screen closes. Be aware: the device has no hardware-backed keystore, and the data
partition is FAT, which has no file permissions, so on the device the mode is only
best-effort. The password is stored in clear text, like the Wi-Fi passwords in
`/mnt/ext1/eros/wpa_supplicant.conf`; anyone who connects the reader as USB storage can
read it. Use an app-specific password you can revoke. Remove account deletes the secret,
the cache and the queued edits (nothing on the server).

### Upgrading from 0.2

Nothing to do: the events folder is still the Local calendar and its files are not touched
until you edit an event. To put a local event on a server, open it and change its Calendar.
`tests/migration.rs` checks this with a 0.2 data set.

## Files

- Events: `/mnt/ext1/eros/calendar/<uid>.ics`, one VEVENT per file, written atomically.
  Override with `ROSIE_CALENDAR_DIR`; in the sim they live in `$ROSIE_SIM_ROOT/eros/calendar`.
  Foreign `.ics` files dropped in the folder are read too (multiple VEVENTs, unknown
  properties and components are preserved on edit).
- `$ROSIE_APP_DATA/last-check`: unix time of the last reminder check, so alarms that
  fired while the app was closed (up to 24 h) show on the next start.
- `$ROSIE_APP_DATA/settings`: sync window (months back / ahead).
- `$ROSIE_APP_DATA/caldav/accounts.json`: accounts and their calendars (URLs, user name,
  display name, colour, show/hide, ctag, sync token, last sync, last error). No password.
- `$ROSIE_APP_DATA/caldav/secrets/<account>.secret`: the password (see Credentials).
- `$ROSIE_APP_DATA/caldav/<account>/<calendar>/cache.json`: the calendar's events as the
  server sent them (href, ETag, iCalendar text, pending flags), one file per calendar
  because FAT is slow with thousands of small files; `outbox.json` next to it: edits not yet
  on the server, in order.
- The time zone: `/mnt/ext1/eros/timezone` (written by Rosie's Date and time settings).

## Status

Core library, CalDAV sync and UI done; tested on the host (unit and integration tests, an
in-process fake CalDAV server, Radicale 3.9 end to end) and in the sim. Not yet tried on the
device or against iCloud, Fastmail, Nextcloud or any other real provider. Screenshots (sim,
sample data in `sim/data`, scripts in `sim/*.txt`; the account screens are rendered by
`tests/ui_render.rs` against the fake server, see `sim/README.md`):

![month](../../docs/screenshots/calendar-month.png)
![week](../../docs/screenshots/calendar-week.png)
![day](../../docs/screenshots/calendar-day.png)
![editor](../../docs/screenshots/calendar-editor.png)
![reminder](../../docs/screenshots/calendar-reminder.png)
![delete](../../docs/screenshots/calendar-delete.png)
![agenda](../../docs/screenshots/calendar-agenda.png)
![accounts](../../docs/screenshots/calendar-accounts.png)
![add account](../../docs/screenshots/calendar-add-account-http.png)
![add account error](../../docs/screenshots/calendar-add-account-error.png)
![editor with calendar](../../docs/screenshots/calendar-editor-calendar-row.png)
![read-only](../../docs/screenshots/calendar-detail-read-only.png)

Regenerate: copy `sim/data/*.ics` to `$ROSIE_SIM_ROOT/eros/calendar`, then
`ROSIE_PLATFORM=sim ROSIE_SIM_ROOT=... ROSIE_SIM_SCRIPT=sim/month.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-calendar`
(`reminder.txt` also needs `last-check` = 1796719260 in `ROSIE_APP_DATA`).

## Notes and limits

- Time zones: the device zone is the IANA name Rosie saves in `/mnt/ext1/eros/timezone`
  (else the clock's current offset). eros ships no zoneinfo, so zones come from a TZif file
  under `/usr/share/zoneinfo` when one exists, else from the rules table built into the
  Rosie SDK (`rosie_platform::tz`). That table holds each zone's *current* rule only, so
  dates before a zone last changed its DST rules use today's rule. TZIDs are resolved as:
  IANA name (also with Mozilla/Evolution prefixes and common aliases) → a VTIMEZONE found in
  the calendar data → ~50 Windows zone names (Outlook/Exchange) → otherwise floating local
  time. Repeating events expand in their own zone (a 09:00 Paris meeting stays 09:00 Paris
  across DST) and are shown in the device zone; a time in a DST gap moves forward, an
  ambiguous one takes the first occurrence. New timed events are written with
  `TZID=<device zone>` and a generated VTIMEZONE (UTC when no zone is set).
- Editing a repeating event edits the whole series (its first date shows in the editor);
  single-occurrence overrides are read and shown but not created. Repeat choices are
  plain Daily/Weekly/Monthly/Yearly; untouched complex rules (BYDAY, COUNT, UNTIL) are kept.
- Only one reminder per event is editable; other alarms are preserved if untouched.
- iCalendar coverage: VEVENT with DTSTART/DTEND/DURATION, all-day, UTC, floating and TZID
  times, RRULE FREQ=DAILY/WEEKLY/MONTHLY/YEARLY with INTERVAL, COUNT, UNTIL, BYDAY (with
  ordinals), BYMONTHDAY, BYMONTH, BYSETPOS, WKST; EXDATE, RDATE (PERIOD: start only),
  RECURRENCE-ID overrides, STATUS:CANCELLED (hidden). Line folding, escaping, RFC 6868 caret
  parameters. Unknown properties, parameters and components (VALARM, ATTENDEE, X-*, VTODO,
  VJOURNAL, ...) are kept on edit. Not handled: FREQ=HOURLY and finer, BYWEEKNO, BYYEARDAY,
  BYHOUR/BYMINUTE (the event shows its first instance only, the rule is kept),
  `RECURRENCE-ID;RANGE=THISANDFUTURE`. VTODO (tasks) is not shown.
- Expansion is bounded (200,000 periods walked, 5,000 instances per event per query);
  5,000 events with 1,000 repeating ones expand for a month in about 30 ms on the computer.

## Core library (UI-free)

`civil` (dates), `ical` (RFC 5545 lines), `event` (model, `Calendar` file), `rrule` and
`expand` (recurrence), `views` (month/week/day models), `alarms` (due reminders,
`ReminderState`), `store` (directory CRUD), `tz` (device zone, TZID resolution, VTIMEZONE),
`caldav` (HTTP, discovery, accounts and secrets, per-calendar cache and outbox, sync, the
background `CalDav` service). The UI is `ui/`; it only maps these models to widgets.
