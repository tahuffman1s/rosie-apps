# Weather

Current conditions, the next 24 hours and 10 days for places you save, drawn for e-ink.
App id `eros.weather`, permissions `wifi`, `network`. No account, no API key, no tracking.

## Using it

- First start: "Add a place" opens the search. Type a town (on-screen keyboard, Enter searches),
  tap a result. Add the country to narrow it down: "Paris, France". Up to 12 places.
- Forecast screen: `Now | 10 days`. The place row (arrows, or the page keys, or a swipe left/right)
  switches places. Places, Refresh and Settings buttons under it. One status line says how old the
  forecast is ("Updated 20 min ago"), "Updating…", or why it could not be updated.
  - Now: condition glyph, temperature, condition, feels like, today's high and low; wind (with
    gusts and direction), humidity, precipitation now and expected today, sunrise and sunset;
    the next 24 hours as glyphs every 3 h, a temperature line and chance-of-precipitation bars.
  - 10 days: one row per day with glyph, chance of precipitation and a min/max bar on a shared scale.
- Places: tap a place to show it; ^ moves it up; the bin removes it (asks first; its cache goes too).
- Settings: °C/°F, km/h / mph / m/s / kn, mm/in, clock (System follows Rosie's 12/24 h choice,
  or 12 h / 24 h), automatic refresh (off, 30 min, 1 h, 3 h; only while the app is open).
- Back returns to the forecast (exits from there); Home exits.

## Data source and terms

[Open-Meteo](https://open-meteo.com/): forecast API (`api.open-meteo.com/v1/forecast`) and
geocoding API (`geocoding-api.open-meteo.com/v1/search`), HTTPS, no key.

- Licence: the data is CC BY 4.0. Attribution "Weather data by Open-Meteo.com (CC BY 4.0)" is on every
  screen that shows data; Settings has the full credit (Open-Meteo, CC BY 4.0, GeoNames place names,
  values converted to your units by this app). The terms ask for a link next to the data: the
  device has no browser, so the address is written out.
- Free tier: non-commercial use only (private or non-profit apps without subscriptions or ads, which
  this app is), under 600 calls a minute, 5,000 an hour, 10,000 a day and 300,000 a month, counted
  per IP address. One forecast call is weighted about 2.2 calls (`X-RateLimit-Cost`). Open-Meteo may
  block clients that misuse it. Commercial use would need their paid API (key, `customer-` host).
  Terms read on 2026-12-10: https://open-meteo.com/en/terms, https://open-meteo.com/en/licence.
- Requests stay far below the limits: one forecast per place on start when the cache is 30 min or
  older, then at most once per refresh interval while the app is open, manual Refresh at most once a
  minute per place, never two requests for the same place at once. After an error it waits 5 minutes
  before trying again by itself.
- Privacy: the search sends only the name you type; a forecast sends only the place's coordinates.
  The User-Agent is `rosie-weather/<version> (+https://github.com/tahuffman1s/rosie-apps)`. No IP-based
  location lookup, no analytics. (Open-Meteo, like any server, sees the device's IP address.)

## Network

ureq 2 with rustls and the webpki root certificates, the same stack as Rosie's store and updater;
certificates and host names are checked (expired, self-signed, wrong-host and untrusted-root test
servers are refused, see `examples/fetch.rs --url`). Timeouts: connect 10 s, read 20 s, whole request
30 s. Bodies are read through a size cap (forecast 256 KiB, search 64 KiB; real answers are about
4 KB) and parsed into typed structs on the worker thread, never on the UI thread.

States: Wi-Fi off (cached forecast with its age, "Turn on Wi-Fi" button, fetches once connected),
waiting for Wi-Fi, no cache yet, place not found, HTTP errors (429 explained), timeouts, TLS errors,
and the clock not set (before 2024: no request is made, the screen explains that secure connections
need the right date; certificate date errors with a set clock also point at the date and time).

## Time zones

The API is asked for `timezone=auto`: every time it returns is the place's local wall-clock time, and
`utc_offset_seconds` gives the place's current offset. The app shows those times as they are (never
the device's zone). "Now" at a place is the device's UTC time plus that offset; the hourly chart
starts at that hour and the 10-day list at that date, so a cache from yesterday still starts at the
current hour. A DST change inside the forecast window is in the API's times already; only "now" uses
the single offset of the fetch time.

## Files

`$ROSIE_APP_DATA` (`/mnt/ext1/eros/app-data/eros.weather/`):

- `settings.json`: units, clock, refresh, saved places, current place.
- `cache/<lat>_<lon>.json`: the last good forecast per place (versioned; written atomically;
  wrong-version, corrupt or oversized files are ignored; removed with the place).

Start-up reads only these small files, so the cached forecast is on the first frame.

## Overnight refresh (not done)

The app model has no background daemon and no hook an app can register for. Rosie has its own
overnight maintenance (`app/src/overnight.rs`: RTC alarm wake, Wi-Fi on, update check and Calibre
sync, then sleep), but it is internal to Rosie. If Rosie grew an app hook there (for example an
`overnight = "bin/weather --refresh"` key in `app.toml`, run headless with a time limit), weather
could fetch every saved place's forecast into `cache/` so the morning start shows fresh data.
Nothing of that is implemented.

## Screenshots

From the simulator with recorded data (`WEATHER_DEMO=<scene>`, scripts in `sim/`):

![now](../../docs/screenshots/weather-sunny.png)
![rain](../../docs/screenshots/weather-rain.png)
![snow](../../docs/screenshots/weather-snow.png)
![night](../../docs/screenshots/weather-night.png)
![10 days](../../docs/screenshots/weather-days.png)
![places](../../docs/screenshots/weather-places.png)
![search](../../docs/screenshots/weather-search.png)
![not found](../../docs/screenshots/weather-notfound.png)
![settings](../../docs/screenshots/weather-settings.png)
![offline](../../docs/screenshots/weather-offline.png)
![no cache](../../docs/screenshots/weather-nocache.png)
![clock not set](../../docs/screenshots/weather-clock.png)
![error](../../docs/screenshots/weather-error.png)
![first start](../../docs/screenshots/weather-empty.png)
![12 h, °F](../../docs/screenshots/weather-h12.png)

Regenerate one (scenes: sunny, rain, snow, snow-night, night, days, places, search, search-kb,
notfound, settings, confirm, offline, nocache, clock, error, empty, h12):

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) WEATHER_DEMO=rain \
  ROSIE_SIM_SCRIPT=apps/weather/sim/rain.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-weather
```

Demo scenes read the fixtures from the source tree and never use the network. Without
`WEATHER_DEMO` the sim uses the real network.

## Tests

`cargo test -p rosie-weather`: parsing of recorded real responses (`tests/fixtures/`, fetched
2026-12-10: Phoenix, Bergen, Helsinki, Yellowknife, Tokyo, geocoding for Bergen, Springfield, São Paulo,
nothing found, an HTTP 400 body), WMO codes, unit conversion and formatting, 12/24 h, dates and
place-local "now", cache round-trip and staleness, settings, the worker with an injected transport
(errors, clock not set, search supersession), and headless UI runs (`tests/ui.rs`: cache on first frame,
fetch policy, place switching, search and add, settings, Wi-Fi off, clock, 429, refresh throttle,
remove). `cargo run -p rosie-weather --example fetch -- "Bergen"` does a live search and forecast;
`--example glyphs <out.pgm>` draws all weather glyphs.

## Modules

`model` (data), `api` (URLs, parsing), `wmo` (codes to text and glyph), `units`, `time`, `cache`,
`settings`, `net` (transport, worker thread), `icons` (original weather line art, SVG rasterised once
per size), `ui` (screens, chart and row widgets, demo scenes).

## Status

Sim only; not yet run on the device. The weather glyphs and the tile icon are original artwork for
this repository (AGPL-3.0-or-later).
