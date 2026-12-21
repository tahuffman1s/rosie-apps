# Almanac

The sky, a day to a page. App id `eros.almanac`, no permissions, no network: everything is
worked out on the reader from its clock and a place you choose.

![A day](../../docs/screenshots/almanac-day.png)
![A month of moons](../../docs/screenshots/almanac-month.png)

## Using it

- **The moon** as it stands that evening (at 21:00): its phase, how much of it is lit, when it
  rises and sets on that day, and the next new or full moon. South of the equator it is drawn
  the way it is seen there, upside down.
- **The sun's way** through the day, from midnight to midnight: day above the line, night under
  it, and a dot where the sun is now. Under it sunrise, sunset, how long the day is, how that
  compares with the day before, and where the light is going.
- **Day before / Day after** or the page keys turn the days, up to 20 years either way.
  "Today" comes back.
- **Month of moons** shows a month at a time; tap a day to see its page.
- **Place**: 125 cities. The nearest one does. Without a place there is still the moon.

Times are by the reader's clock **as it is set now**: on a page on the other side of a change to
or from summer time they are an hour out, and for a place in another time zone they are in the
reader's, not the place's. The date must be set.

## How it is worked out

After Jean Meeus, *Astronomical Algorithms*: the sun to about 0.01°, the moon from the largest
40 terms of its theory. The tests hold it against published times: new and full moons to 6
minutes, equinoxes and solstices to 20, sunrise and sunset to 3, the book's worked examples, and
two total eclipses (Dallas 2024, Reykjavik 2026), where the moon has to stand before the sun.
Hills, and weather that bends the light more than usual, are not known to it. Not for
navigation.

## Screens

![Summer](../../docs/screenshots/almanac-summer.png)
![South](../../docs/screenshots/almanac-south.png)
![Polar night](../../docs/screenshots/almanac-polar.png)
![No place yet](../../docs/screenshots/almanac-noplace.png)
![Places](../../docs/screenshots/almanac-places.png)
![Clock not set](../../docs/screenshots/almanac-noclock.png)

Regenerate one:

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) \
  ALMANAC_DEMO=day ROSIE_SIM_SCRIPT=apps/almanac/sim/day.txt ROSIE_SIM_OUT=out.png \
  cargo run -p rosie-almanac
```

## Status

Sim only; not yet run on the device.

## Modules

`sky` (the astronomy), `day` (what is said about a day, in words), `places`, `store` (the place
chosen), `ui` (state and messages; `views` the screens; `widgets` the moon and the sun's way
drawn by hand; `demo` scenes). `cargo test -p rosie-almanac`.
