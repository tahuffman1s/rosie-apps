//! The screens.

use rosie_app::rosie_platform::LocalTime;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, Ctx};

use super::widgets::{moon, sun_path};
use super::{AlmanacApp, Msg, Screen, PER_PAGE};
use crate::day::{long_date, month_of, Page, MONTHS};
use crate::places::PLACES;
use crate::sky::{elongation, Sun};

fn pad(el: El<Msg>) -> El<Msg> {
    padding(Insets::xy(MARGIN, 0), el).el()
}

/// A figure with its name under it.
fn figure(value: String, name: &str) -> El<Msg> {
    column(vec![
        label(value, HEADLINE).center().lines(1).el(),
        label(name, CAPTION).center().lines(1).el(),
    ])
    .gap(XS)
    .el()
}

impl AlmanacApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        match (self.screen, self.day()) {
            (Screen::Places, _) => app_frame(cx, "Place", Msg::Back, self.places_view()),
            (Screen::Day, Some(day)) => app_frame(cx, "Almanac", Msg::Back, self.day_view(cx, day)),
            (Screen::Month, Some(day)) => app_frame(cx, "Month", Msg::Back, self.month_view(day)),
            (_, None) => {
                let why = if self.clock_read {
                    "Set the date and time in Rosie\u{2019}s settings: the sky is worked out from them."
                } else {
                    ""
                };
                app_frame(
                    cx,
                    "Almanac",
                    Msg::Back,
                    column(vec![label(why, BODY).center().el()])
                        .padding(Insets::xy(MARGIN, XXL))
                        .el(),
                )
            }
        }
    }

    fn south(&self) -> bool {
        self.save.place().is_some_and(|p| p.lat < 0.0)
    }

    fn day_view(&self, cx: &Ctx, day: i64) -> El<Msg> {
        let (now, offset) = self.now.unwrap_or_default();
        let page = Page::new(day, offset);
        let place = self.save.place();
        let light = place.map(|p| page.light(p.at()));
        let clock = |t: i64| {
            // To the nearest minute.
            let t = LocalTime::from_unix(t + 30, offset);
            cx.clock_text(t.hour, t.minute)
        };

        let mut about = column(vec![
            label(page.phase.text(), HEADLINE).lines(1).el(),
            label(format!("{:.0}% lit in the evening", page.lit * 100.0), BODY)
                .lines(1)
                .el(),
            label(page.next_text(), BODY).lines(1).el(),
        ])
        .gap(S);
        if let Some(l) = &light {
            about = about.push(label(l.moon_text(clock), BODY).lines(1).el());
        }
        let the_moon = row(vec![])
            .fixed(230, moon(page.elongation, self.south(), 230).el())
            .flex(1, about.el())
            .gap(XL)
            .cross(Cross::Center);

        let mut col = column(vec![
            label(long_date(day), DISPLAY).center().lines(1).el(),
            label(page.season_text(self.south()), CAPTION)
                .center()
                .lines(1)
                .el(),
        ])
        .gap(S)
        .fixed(M as u32, spacer_el())
        .push(pad(the_moon.el()))
        .fixed(M as u32, spacer_el())
        .push(divider().inset(MARGIN).el());
        match (place, light) {
            (Some(p), Some(l)) => {
                let labels = [6, 12, 18].map(|h| cx.clock_text(h, 0));
                let (rise, set) = match l.sun {
                    Sun::Rises(r, s) => (clock(r), clock(s)),
                    _ => ("\u{2013}".into(), "\u{2013}".into()),
                };
                let figures = row(vec![])
                    .flex(1, figure(rise, "Sunrise"))
                    .flex(1, figure(l.length_text(), "Daylight"))
                    .flex(1, figure(set, "Sunset"));
                col = col
                    .fixed(S as u32, spacer_el())
                    .fixed(
                        210,
                        pad(sun_path(page.from, page.to, p.at(), Some(now), labels).el()),
                    )
                    .push(pad(figures.el()))
                    .push(pad(label(l.change_text(), CAPTION).center().lines(1).el()))
                    .fixed(M as u32, spacer_el())
                    .push(pad(label(l.outlook(), BODY_SERIF.italic())
                        .center()
                        .lines(2)
                        .el()));
            }
            _ => {
                col = col
                    .fixed(L as u32, spacer_el())
                    .push(pad(label("Choose a place near you to see when the sun and the moon rise and set there, and how long the day is.", BODY).center().el()))
                    .fixed(S as u32, spacer_el())
                    .push(pad(primary("Choose a place", Msg::Places).el()));
            }
        }
        let turn = row(vec![])
            .flex(1, secondary("Day before", Msg::Turn(-1)).el())
            .flex(1, secondary("Today", Msg::Today).el())
            .flex(1, secondary("Day after", Msg::Turn(1)).el())
            .gap(M);
        let more = row(vec![])
            .flex(1, quiet("Month of moons", Msg::Month).el())
            .flex(
                1,
                quiet(place.map_or("Place", |p| p.name), Msg::Places).el(),
            )
            .gap(M);
        col.spacer()
            .push(pad(turn.el()))
            .push(pad(more.el()))
            .padding(Insets::new(M, 0, M, 0))
            .el()
    }

    fn month_view(&self, day: i64) -> El<Msg> {
        let (_, offset) = self.now.unwrap_or_default();
        let (first, count) = month_of(day, self.month);
        let t = LocalTime::from_unix(first * 86_400, 0);
        let today = self.today();
        let mut cells: Vec<El<Msg>> = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .iter()
            .map(|d| label(*d, CAPTION).center().lines(1).el())
            .collect();
        cells.extend((0..t.weekday).map(|_| spacer_el()));
        for d in first..first + count {
            // The moon of the evening, as on the day's own page.
            let evening = d * 86_400 - i64::from(offset) + 21 * 3600;
            let style = if Some(d) == today {
                LABEL.weight(700)
            } else {
                LABEL.color(INK_2)
            };
            let name = if Some(d) == today {
                format!("\u{2022} {} \u{2022}", d - first + 1)
            } else {
                (d - first + 1).to_string()
            };
            let cell = column(vec![
                center(moon(elongation(evening as f64), self.south(), 76).el()).el(),
                label(name, style).center().lines(1).el(),
            ])
            .gap(XS);
            cells.push(tappable(cell.el(), Msg::Show(d)).el());
        }
        let turn = row(vec![])
            .flex(1, secondary("Month before", Msg::Turn(-1)).el())
            .flex(1, secondary("Month after", Msg::Turn(1)).el())
            .gap(M);
        column(vec![
            label(
                format!("{} {}", MONTHS[(t.month as usize).clamp(1, 12) - 1], t.year),
                DISPLAY,
            )
            .center()
            .lines(1)
            .el(),
            grid(7, S, L, cells).el(),
        ])
        .gap(L)
        .spacer()
        .push(
            label("Tap a day to see it.", CAPTION)
                .center()
                .lines(1)
                .el(),
        )
        .push(turn.el())
        .padding(Insets::xy(MARGIN, M))
        .el()
    }

    fn places_view(&self) -> El<Msg> {
        let (range, pages) = page_range(PLACES.len(), PER_PAGE, self.page);
        let chosen = self.save.place();
        let mut col = column(vec![]);
        for i in range {
            let p = &PLACES[i];
            let mut r = list_row(p.name).on_tap(Msg::Pick(i));
            if chosen == Some(p) {
                r = r
                    .title_style(BODY.weight(700))
                    .trailing(Trailing::Text("Chosen".into()));
            }
            col = col.push(r.el());
        }
        col.spacer()
            .push(pad(label(
                "Not there? The nearest one does; a minute or two is all it changes.",
                CAPTION,
            )
            .center()
            .el()))
            .push(pad(
                pager(self.page, pages, Msg::Turn(-1), Msg::Turn(1)).el()
            ))
            .padding(Insets::new(S, 0, M, 0))
            .el()
    }
}
