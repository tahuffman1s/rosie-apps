//! Widget trees of the screens.

use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, Ctx};

use super::widgets::*;
use super::{Msg, Net, Phase, Tab, WeatherApp};
use crate::icons::Glyph;
use crate::model::{Day, Forecast, Hour, LocalDateTime, Place};
use crate::net::FetchError;
use crate::net::NetError;
use crate::settings::MAX_PLACES;
use crate::time::{self, date_of, fmt_time, place_now, weekday, weekday_short};
use crate::units::*;
use crate::wmo;

const BIG: TextStyle = TextStyle::new(Family::Sans, 46.0, 600, 1.0);
const COND: TextStyle = TextStyle::new(Family::Sans, 13.0, 600, 1.25);
const ATTRIBUTION: &str = "Weather data by Open-Meteo.com (CC BY 4.0)";
const ABOUT: &str = "Weather data by Open-Meteo.com, licensed CC BY 4.0 (creativecommons.org/licenses/by/4.0). \
Place names from GeoNames (CC BY 4.0). Values converted to your units by this app. Free for non-commercial use.";
const PRIVACY: &str = "Only the name you type is sent to Open-Meteo\u{2019}s place search.";

fn minutes(t: LocalDateTime) -> i64 {
    time::days_from_civil(i64::from(t.year), i64::from(t.month), i64::from(t.day)) * 1440
        + i64::from(t.hour) * 60
        + i64::from(t.minute)
}

fn dash_or(t: Option<LocalDateTime>, h24: bool) -> String {
    t.map_or("\u{2014}".into(), |t| fmt_time(t, h24))
}

impl WeatherApp {
    fn h24(&self, cx: &Ctx) -> bool {
        resolve_h24(self.settings.clock, WeatherApp::system_h24(cx))
    }

    fn pad_col() -> Flex<Msg> {
        column(vec![])
            .padding(Insets::new(S, MARGIN, M, MARGIN))
            .gap(S)
    }

    // ---------------------------------------------------------------- forecast

    pub(super) fn forecast_view(&mut self, cx: &Ctx) -> El<Msg> {
        let Some(place) = self.settings.current_place().cloned() else {
            return self.empty_view(cx);
        };
        self.ensure_loaded(&place);
        let (status, wifi_button) = self.status_line();
        let n = self.settings.places.len();
        let region = if n > 1 {
            let at = format!("{} of {n}", self.settings.current + 1);
            if place.region.is_empty() {
                at
            } else {
                format!("{} \u{b7} {at}", place.region)
            }
        } else {
            place.region.clone()
        };
        let mut col = Self::pad_col().gap(S);
        col = col.push(
            segmented(
                vec!["Now".into(), "10 days".into()],
                usize::from(self.tab == Tab::Days),
                Msg::Tab,
            )
            .el(),
        );
        let names = column(vec![])
            .push(label(place.name.clone(), TITLE).lines(1).center().el())
            .push(label(region, CAPTION).lines(1).center().el());
        col = col.push(
            row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .item(
                    Size::Auto,
                    icon_button(Icon::Back, Msg::PrevPlace)
                        .enabled(n > 1)
                        .grey(if n > 1 { INK } else { INK_3 })
                        .el(),
                )
                .flex(1, names.el())
                .item(
                    Size::Auto,
                    icon_button(Icon::Forward, Msg::NextPlace)
                        .enabled(n > 1)
                        .grey(if n > 1 { INK } else { INK_3 })
                        .el(),
                )
                .el(),
        );
        col = col.push(
            row(vec![])
                .gap(S)
                .flex(
                    1,
                    secondary("Places", Msg::OpenPlaces)
                        .icon(Icon::Hero("map-pin"))
                        .el(),
                )
                .flex(
                    1,
                    secondary("Refresh", Msg::Refresh)
                        .icon(Icon::Hero("arrow-path"))
                        .el(),
                )
                .flex(
                    1,
                    secondary("Settings", Msg::OpenSettings)
                        .icon(Icon::Hero("cog-6-tooth"))
                        .el(),
                )
                .el(),
        );
        if !status.is_empty() {
            col = col.push(label(status, BODY.weight(500)).center().lines(2).el());
        }
        if wifi_button {
            col = col.push(
                primary("Turn on Wi-Fi", Msg::WifiOn)
                    .icon(Icon::Hero("wifi"))
                    .el(),
            );
        }
        let content = match self.forecast_of(&place).cloned() {
            None => self.no_forecast_el(&place),
            Some(f) => match self.tab {
                Tab::Now => self.now_el(cx, &f),
                Tab::Days => self.days_el(cx, &f),
            },
        };
        col = col.flex(1, content);
        if self.forecast_of(&place).is_some() {
            col = col.push(label(ATTRIBUTION, CAPTION).center().lines(1).el());
        }
        app_frame(cx, "Weather", Msg::Close, col.el())
    }

    /// What to say when there is no forecast for the place: text lines and the button that
    /// goes with them (label, message, whether it is the Wi-Fi button).
    pub(super) fn no_forecast_parts(
        &self,
        place: &Place,
    ) -> (String, Option<(&'static str, Msg, bool)>) {
        let key = super::key_of(place);
        let err = self.errors.get(&key);
        let retry = |l: &'static str| Some((l, Msg::Refresh, false));
        if self.in_flight.contains(&key) {
            return (
                format!("Getting the forecast for {}\u{2026}", place.name),
                None,
            );
        }
        if let Some(FetchError::Net(NetError::ClockNotSet)) = err {
            return (
                "The device clock is not set. Secure connections need the right date and time, so the forecast cannot be fetched. Set the date and time in Rosie\u{2019}s settings, then try again.".into(),
                retry("Try again"),
            );
        }
        match self.blocked {
            Some(Net::Off) => (
                format!("No forecast saved for {} yet. Connect to Wi-Fi to get one.", place.name),
                Some(("Turn on Wi-Fi", Msg::WifiOn, true)),
            ),
            Some(Net::Waiting) => ("Waiting for Wi-Fi\u{2026}".into(), None),
            Some(Net::Down) => (
                format!("No forecast saved for {} yet. The device is not connected to Wi-Fi. Connect to a network in Rosie\u{2019}s Wi-Fi settings, then try again.", place.name),
                retry("Try again"),
            ),
            _ => match err {
                Some(e) => (format!("Could not get the forecast for {}.\n{}", place.name, e.message()), retry("Try again")),
                None => (format!("No forecast saved for {} yet.", place.name), retry("Get the forecast")),
            },
        }
    }

    fn no_forecast_el(&self, place: &Place) -> El<Msg> {
        let (text, button) = self.no_forecast_parts(place);
        let mut col = column(vec![]).gap(L).padding(Insets::xy(0, XL));
        for line in text.split('\n') {
            col = col.push(label(line.to_string(), BODY).center().el());
        }
        if let Some((l, m, wifi)) = button {
            let b = if wifi {
                primary(l, m).icon(Icon::Hero("wifi"))
            } else {
                primary(l, m)
            };
            col = col.push(b.el());
        }
        col.el()
    }

    fn out_of_date_el(&self) -> El<Msg> {
        column(vec![])
            .gap(L)
            .padding(Insets::xy(0, XL))
            .push(label("This forecast is out of date.", TITLE).center().el())
            .push(
                label("Connect to Wi-Fi and tap Refresh to get a new one.", BODY)
                    .center()
                    .el(),
            )
            .el()
    }

    fn now_el(&self, cx: &Ctx, f: &Forecast) -> El<Msg> {
        let h24 = self.h24(cx);
        let now = self.now();
        let pn = place_now(now, f.utc_offset_s);
        let start = LocalDateTime { minute: 0, ..pn };
        let hours: Vec<Hour> = f
            .hourly
            .iter()
            .filter(|h| h.time >= start)
            .take(CHART_HOURS)
            .cloned()
            .collect();
        if hours.is_empty() {
            return self.out_of_date_el();
        }
        let cur = &f.current;
        let today: Option<&Day> = f.daily.iter().find(|d| d.date == date_of(pn));
        let s = &self.settings;

        let mut text = column(vec![])
            .push(label(fmt_temp(cur.temp_c, s.temp), BIG).lines(1).el())
            .push(label(wmo::text(cur.code), COND).lines(1).el())
            .push(
                label(
                    format!("Feels like {}", fmt_temp(cur.feels_c, s.temp)),
                    BODY,
                )
                .lines(1)
                .el(),
            );
        if let Some(d) = today {
            text = text.push(
                label(
                    format!(
                        "High {}   Low {}",
                        fmt_temp(d.tmax_c, s.temp),
                        fmt_temp(d.tmin_c, s.temp)
                    ),
                    BODY,
                )
                .lines(1)
                .el(),
            );
        }
        if minutes(pn) - minutes(cur.time) > 90 {
            text = text.push(
                label(format!("As of {}", fmt_time(cur.time, h24)), CAPTION)
                    .lines(1)
                    .el(),
            );
        }
        let hero = row(vec![])
            .gap(L)
            .cross(Cross::Center)
            .fixed(
                160,
                glyph_view(&self.glyphs, wmo::glyph(cur.code, cur.is_day), 160).el(),
            )
            .flex(1, text.el());

        let tile = |g: Glyph, value: String, caption: String| -> El<Msg> {
            MetricTile {
                glyphs: self.glyphs.clone(),
                glyph: g,
                value,
                caption,
                r: Default::default(),
            }
            .el()
        };
        let prob = today
            .and_then(|d| d.precip_prob)
            .map(|p| format!("{p}% chance today"))
            .unwrap_or_else(|| "Expected today".into());
        let tiles = vec![
            tile(
                Glyph::Wind,
                format!(
                    "{} {}",
                    fmt_wind(cur.wind_kmh, s.wind),
                    compass(cur.wind_dir_deg)
                ),
                format!("Gusts {}", fmt_wind(cur.gust_kmh, s.wind)),
            ),
            tile(
                Glyph::Humidity,
                format!("{}%", cur.humidity),
                "Humidity".into(),
            ),
            tile(
                Glyph::Rain,
                fmt_precip(cur.precip_mm, s.precip),
                "Precipitation now".into(),
            ),
            tile(
                Glyph::Umbrella,
                today.map_or("\u{2014}".into(), |d| fmt_precip(d.precip_mm, s.precip)),
                prob,
            ),
            tile(
                Glyph::Sunrise,
                dash_or(today.and_then(|d| d.sunrise), h24),
                "Sunrise".into(),
            ),
            tile(
                Glyph::Sunset,
                dash_or(today.and_then(|d| d.sunset), h24),
                "Sunset".into(),
            ),
        ];

        // Chart: probability bars where the model has them, amounts otherwise.
        let have_prob = hours.iter().any(|h| h.precip_prob.is_some());
        let unit_txt = if s.precip == PrecipUnit::Mm {
            "mm"
        } else {
            "in"
        };
        let (bars, labels, caption) = if have_prob {
            (
                Bars::Chance,
                ["100%".to_string(), "50%".into(), "0%".into()],
                "Chance of precipitation".to_string(),
            )
        } else {
            let max = hours
                .iter()
                .map(|h| h.precip_mm)
                .fold(1.0f32, f32::max)
                .ceil();
            let num = |mm: f32| {
                let v = precip_value(mm, s.precip);
                if s.precip == PrecipUnit::Mm {
                    format!("{v:.1}")
                } else {
                    format!("{v:.2}")
                }
            };
            (
                Bars::Amount { max_mm: max },
                [num(max), num(max / 2.0), "0".into()],
                format!("Precipitation per hour ({unit_txt})"),
            )
        };
        let old = (hours.len() < CHART_HOURS).then(|| {
            format!(
                "Only {} more hours in this forecast: it is old. Refresh for more.",
                hours.len()
            )
        });
        let chart = HourChart {
            glyphs: self.glyphs.clone(),
            hours,
            unit: s.temp,
            h24,
            bars,
            scale_labels: labels,
            caption,
            r: Default::default(),
        };

        let col = column(vec![])
            .gap(M)
            .push(hero.el())
            .push(grid(2, L, 0, tiles).el())
            .flex(1, chart.el());
        let col = match old {
            Some(t) => col.push(label(t, BODY.weight(500)).center().lines(2).el()),
            None => col,
        };
        col.el()
    }

    fn days_el(&self, cx: &Ctx, f: &Forecast) -> El<Msg> {
        let _ = cx;
        let pn = place_now(self.now(), f.utc_offset_s);
        let today = date_of(pn);
        let days: Vec<&Day> = f
            .daily
            .iter()
            .filter(|d| d.date >= today)
            .take(10)
            .collect();
        if days.is_empty() {
            return self.out_of_date_el();
        }
        let lo = days.iter().map(|d| d.tmin_c).fold(f32::MAX, f32::min);
        let hi = days.iter().map(|d| d.tmax_c).fold(f32::MIN, f32::max);
        let u = self.settings.temp;
        let mut col = column(vec![]);
        for d in days {
            let is_today = d.date == today;
            col = col.flex(
                1,
                DayRow {
                    glyphs: self.glyphs.clone(),
                    weekday: if is_today {
                        "Today".into()
                    } else {
                        weekday_short(weekday(d.date)).into()
                    },
                    date: format!("{} {}", d.date.day, time::month_short(d.date.month)),
                    today: is_today,
                    glyph: wmo::glyph(d.code, true),
                    prob: d.precip_prob,
                    lo_text: fmt_temp(d.tmin_c, u),
                    hi_text: fmt_temp(d.tmax_c, u),
                    lo_c: d.tmin_c,
                    hi_c: d.tmax_c,
                    span: (lo, hi),
                    r: Default::default(),
                }
                .el(),
            );
        }
        col.el()
    }

    // ---------------------------------------------------------------- empty

    fn empty_view(&mut self, cx: &Ctx) -> El<Msg> {
        let col = column(vec![])
            .gap(XL)
            .padding(Insets::xy(MARGIN, XXL))
            .push(glyph_view(&self.glyphs, Glyph::PartlyCloudyDay, 160).el())
            .push(label("No places yet", TITLE).center().el())
            .push(label("Add a town or city to see its weather now, in the next 24 hours and over 10 days.", BODY).center().el())
            .push(primary("Add a place", Msg::AddPlace).icon(Icon::Plus).el())
            .push(secondary("Settings", Msg::OpenSettings).icon(Icon::Hero("cog-6-tooth")).el())
            .spacer();
        app_frame(cx, "Weather", Msg::Close, col.el())
    }

    // ---------------------------------------------------------------- places

    pub(super) fn places_view(&mut self, cx: &Ctx) -> El<Msg> {
        let places = self.settings.places.clone();
        for p in &places {
            self.ensure_loaded(p);
        }
        let n = places.len();
        let mut list = paged(self.page, Msg::PagePrev, Msg::PageNext).report(self.sink.clone());
        for (i, p) in places.iter().enumerate() {
            let fc = self.forecast_of(p);
            let lead: El<Msg> = match fc {
                Some(f) => glyph_view(
                    &self.glyphs,
                    wmo::glyph(f.current.code, f.current.is_day),
                    40,
                )
                .el(),
                None => glyph_view(&self.glyphs, Glyph::Unknown, 40).el(),
            };
            let temp = fc.map_or(String::new(), |f| {
                fmt_temp(f.current.temp_c, self.settings.temp)
            });
            let up = Icon::Hero("chevron-up");
            let trailing = row(vec![])
                .gap(XS)
                .cross(Cross::Center)
                .push(label(temp, TITLE).right().lines(1).el())
                .item(
                    Size::Auto,
                    icon_button(up, Msg::MoveUp(i))
                        .enabled(i > 0)
                        .grey(if i > 0 { INK } else { LINE })
                        .el(),
                )
                .item(Size::Auto, icon_button(Icon::Trash, Msg::AskRemove(i)).el());
            let is_cur = i == self.settings.current;
            let mut r = list_row(p.name.clone())
                .subtitle(p.region.clone())
                .leading(lead)
                .trailing(Trailing::El(trailing.el()))
                .title_style(if is_cur { BODY.weight(700) } else { BODY })
                .on_tap(Msg::SelectPlace(i));
            if i + 1 == n {
                r = r.no_divider();
            }
            list = list.item(r.el());
        }
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, M, 0))
            .flex(1, list.el());
        let mut foot = column(vec![]).gap(S).padding(Insets::xy(MARGIN, 0));
        if n >= MAX_PLACES {
            foot = foot.push(
                label(
                    format!(
                        "{n} places are saved, the most there can be. Remove one to add another."
                    ),
                    CAPTION,
                )
                .center()
                .lines(2)
                .el(),
            );
        } else {
            foot = foot.push(primary("Add place", Msg::AddPlace).icon(Icon::Plus).el());
        }
        col = col.push(foot.el());
        app_frame(cx, "Places", Msg::Back, col.el())
    }

    pub(super) fn confirm_view(&self, cx: &Ctx, i: usize) -> El<Msg> {
        let name = self
            .settings
            .places
            .get(i)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let col = column(vec![])
            .gap(XL)
            .padding(Insets::xy(MARGIN, XXL))
            .push(
                label(format!("Remove {name}?"), TITLE)
                    .center()
                    .lines(2)
                    .el(),
            )
            .push(
                label(
                    "Its saved forecast is deleted too. You can add the place again later.",
                    BODY,
                )
                .center()
                .el(),
            )
            .push(primary("Remove", Msg::ConfirmRemove(i)).el())
            .push(secondary("Keep", Msg::Back).el())
            .spacer();
        app_frame(cx, "Remove place", Msg::Back, col.el())
    }

    // ---------------------------------------------------------------- search

    pub(super) fn search_view(&mut self, cx: &Ctx) -> El<Msg> {
        let sr = &self.search;
        let mut field = text_field(&sr.query, "Place name")
            .focused(sr.kb_open)
            .on_tap_at(Msg::FocusField);
        if sr.kb_open {
            field = field.cursor(sr.cursor);
        }
        let pad = |el: El<Msg>| -> El<Msg> { padding(Insets::xy(MARGIN, 0), el).el() };
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, M, 0))
            .fixed(FIELD_H, pad(field.el()));
        let privacy = pad(label(PRIVACY, CAPTION).center().lines(2).el());
        if sr.kb_open {
            col = col.push(privacy).spacer();
            if !cx.has_keyboard() {
                // Edge to edge, as in every app: the keyboard has its own margin.
                col = col.push(
                    keyboard(sr.kb, Msg::Key)
                        .cursor_keys(true)
                        .enter_label("Search")
                        .el(),
                );
            }
            return app_frame(cx, "Add place", Msg::Back, col.el());
        }
        let msg = |s: String| -> El<Msg> {
            column(vec![])
                .padding(Insets::xy(MARGIN, L))
                .gap(L)
                .push(label(s, BODY).center().el())
                .el()
        };
        let body: El<Msg> = match &sr.phase {
            Phase::Idle => column(vec![])
                .gap(L)
                .padding(Insets::xy(MARGIN, L))
                .push(label("Type the name of a town or city.", BODY).center().el())
                .push(primary("Type a name", Msg::FocusField(sr.query.chars().count())).el())
                .el(),
            Phase::Searching(_) => msg("Searching\u{2026}".into()),
            Phase::WaitNet(_, Net::Off) => column(vec![])
                .gap(L)
                .padding(Insets::xy(MARGIN, L))
                .push(label("Wi-Fi is off, so places cannot be searched.", BODY).center().el())
                .push(primary("Turn on Wi-Fi", Msg::WifiOn).icon(Icon::Hero("wifi")).el())
                .el(),
            Phase::WaitNet(_, Net::Waiting) => msg("Waiting for Wi-Fi\u{2026}".into()),
            Phase::WaitNet(..) => column(vec![])
                .gap(L)
                .padding(Insets::xy(MARGIN, L))
                .push(label("The device is not connected to Wi-Fi. Connect to a network in Rosie\u{2019}s Wi-Fi settings, then search again.", BODY).center().el())
                .push(primary("Search again", Msg::RunSearch).el())
                .el(),
            Phase::Failed(_, e) => column(vec![])
                .gap(L)
                .padding(Insets::xy(MARGIN, L))
                .push(label(e.message(), BODY).center().el())
                .push(primary("Try again", Msg::RunSearch).el())
                .el(),
            Phase::Results(q, found) if found.is_empty() => column(vec![])
                .gap(L)
                .padding(Insets::xy(MARGIN, L))
                .push(
                    label(format!("No place called \u{201c}{q}\u{201d}. Check the spelling, or add the country: \u{201c}Paris, France\u{201d}."), BODY)
                        .center()
                        .el(),
                )
                .el(),
            Phase::Results(_, found) => {
                let mut list = paged(self.page, Msg::PagePrev, Msg::PageNext).report(self.sink.clone());
                for (i, p) in found.iter().enumerate() {
                    let mut r = list_row(p.name.clone())
                        .subtitle(p.region.clone())
                        .trailing(Trailing::Text(p.country_code.clone()))
                        .on_tap(Msg::PickResult(i));
                    if i + 1 == found.len() {
                        r = r.no_divider();
                    }
                    list = list.item(r.el());
                }
                list.el()
            }
        };
        col = col.flex(1, body).push(privacy);
        app_frame(cx, "Add place", Msg::Back, col.el())
    }

    // ---------------------------------------------------------------- settings

    pub(super) fn settings_view(&mut self, cx: &Ctx) -> El<Msg> {
        let s = &self.settings;
        let sys = if WeatherApp::system_h24(cx) {
            "System (24 h)"
        } else {
            "System (12 h)"
        };
        let clock = match s.clock {
            ClockPref::System => sys,
            ClockPref::H12 => "12 h",
            ClockPref::H24 => "24 h",
        };
        let temp = if s.temp == TempUnit::C {
            "\u{b0}C"
        } else {
            "\u{b0}F"
        };
        let rows: Vec<(&str, String, Msg)> = vec![
            ("Temperature", temp.into(), Msg::CycleTemp),
            ("Wind", s.wind.label().into(), Msg::CycleWind),
            (
                "Precipitation",
                (if s.precip == PrecipUnit::Mm {
                    "mm"
                } else {
                    "in"
                })
                .into(),
                Msg::CyclePrecip,
            ),
            ("Clock", clock.into(), Msg::CycleClock),
            (
                "Refresh automatically",
                s.refresh.label().to_string(),
                Msg::CycleRefresh,
            ),
        ];
        let mut col = column(vec![]).padding(Insets::new(0, 0, M, 0));
        for (title, value, m) in rows {
            let mut r = list_row(title).trailing(Trailing::Text(value)).on_tap(m);
            if title == "Refresh automatically" {
                r = r.subtitle("Only while the app is open");
            }
            col = col.push(r.el());
        }
        col = col.push(
            column(vec![])
                .gap(S)
                .padding(Insets::new(L, MARGIN, 0, MARGIN))
                .push(label("About", TITLE).el())
                .push(label(ABOUT, BODY.color(INK_2).weight(400)).el())
                .el(),
        );
        col = col.spacer();
        app_frame(cx, "Settings", Msg::Back, col.el())
    }
}
