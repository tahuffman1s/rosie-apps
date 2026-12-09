# Calendar

Month, week and day calendar on plain iCalendar files, with an event editor and
reminders. App id `eros.calendar`, permissions none.

## Controls

- Header X or Home: leave. Segments Month / Week / Day switch the view; the arrows,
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

## Files

- Events: `/mnt/ext1/eros/calendar/<uid>.ics`, one VEVENT per file, written atomically.
  Override with `ROSIE_CALENDAR_DIR`; in the sim they live in `$ROSIE_SIM_ROOT/eros/calendar`.
  Foreign `.ics` files dropped in the folder are read too (multiple VEVENTs, unknown
  properties and components are preserved on edit).
- `$ROSIE_APP_DATA/last-check`: unix time of the last reminder check, so alarms that
  fired while the app was closed (up to 24 h) show on the next start.

## Status

Core library and UI done; tested on the sim only. Screenshots (sim, sample data in
`sim/data`, scripts in `sim/*.txt`):

![month](../../docs/screenshots/calendar-month.png)
![week](../../docs/screenshots/calendar-week.png)
![day](../../docs/screenshots/calendar-day.png)
![editor](../../docs/screenshots/calendar-editor.png)
![reminder](../../docs/screenshots/calendar-reminder.png)
![delete](../../docs/screenshots/calendar-delete.png)

Regenerate: copy `sim/data/*.ics` to `$ROSIE_SIM_ROOT/eros/calendar`, then
`ROSIE_PLATFORM=sim ROSIE_SIM_ROOT=... ROSIE_SIM_SCRIPT=sim/month.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-calendar`
(`reminder.txt` also needs `last-check` = 1796719260 in `ROSIE_APP_DATA`).

## Notes and limits

- Time zones: the device has no tz database. The offset comes from the platform clock
  (`utc_offset`, which is UTC when Rosie has no setting). `Z` times are shifted by it;
  TZID-qualified times are treated as local wall time and the TZID is written back.
  DST changes are not modelled beyond the offset in force now.
- Editing a repeating event edits the whole series (its first date shows in the editor);
  single-occurrence overrides are read and shown but not created. Repeat choices are
  plain Daily/Weekly/Monthly/Yearly; untouched complex rules (BYDAY, COUNT, UNTIL) are kept.
- Only one reminder per event is editable; other alarms are preserved if untouched.

## Core library (UI-free)

`civil` (dates), `ical` (RFC 5545 lines), `event` (model, `Calendar` file), `rrule` and
`expand` (recurrence), `views` (month/week/day models), `alarms` (due reminders,
`ReminderState`), `store` (directory CRUD), `caldav` (sync trait stub, `NoSync`). The UI
is `ui/`; it only maps these models to widgets.
