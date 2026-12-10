# Calendar sim scripts and renders

Scripts (`sim/*.txt`) run with the sim as described in `../README.md`:

    mkdir -p /tmp/cal/eros/calendar /tmp/cal/data && cp sim/data/*.ics /tmp/cal/eros/calendar/
    ROSIE_PLATFORM=sim ROSIE_SIM_ROOT=/tmp/cal ROSIE_APP_DATA=/tmp/cal/data \
      ROSIE_SIM_SCRIPT=sim/agenda.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-calendar

`agenda.txt`, `accounts.txt`, `add-account*.txt` need no account. Screens that show a
synced account (accounts list with three calendars, month with marks, day, agenda with
several calendars, read-only detail, editor with the Calendar row, remove confirmation,
add-account error) are rendered against the in-process fake CalDAV server by a test, which
also leaves the PNGs behind:

    ROSIE_RENDER_DIR=/some/dir cargo test -p rosie-calendar --test ui_render

(`tests/ui_render.rs`; without the variable it does nothing.) In the sim the service clock
is the sim's fixed clock, so edits are pushed with "Sync now" rather than after the 4 s delay.
