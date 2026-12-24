//! The main screen: view switcher, period navigation, the month / week / day / agenda
//! content and the sync status line.

use super::agenda::{self, paginate, Row, AGENDA_DAYS, HEADING_H, PAGE_BUDGET};
use super::marks::{mark_for, mark_view};
use super::widgets::{MonthTile, WeekRow};
use super::*;
use crate::views::{day_view, month_view, week_view};
use rosie_app::app_frame;
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::theme::*;

impl CalApp {
    pub(super) fn browse_view(&mut self, cx: &Ctx) -> El<Msg> {
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, MARGIN, M, MARGIN));
        for (i, a) in self.banner.iter().take(2).enumerate() {
            let (h, m, _) = a.occurrence_start.hms();
            let when = if a.all_day {
                "all day".to_string()
            } else {
                format!("{h:02}:{m:02}")
            };
            let mut text = format!("{} ({})", a.description, when);
            if text.chars().count() > 44 {
                text = text.chars().take(43).collect::<String>() + "\u{2026}";
            }
            col = col.push(primary(format!("Reminder: {text}"), Msg::Dismiss(i)).el());
        }
        if self.banner.len() > 2 {
            col = col.push(
                label(format!("{} more reminders", self.banner.len() - 2), CAPTION)
                    .center()
                    .el(),
            );
        }
        let idx = match self.mode {
            Mode::Month => 0,
            Mode::Week => 1,
            Mode::Day => 2,
            Mode::Agenda => 3,
        };
        let seg = segmented(
            vec!["Month".into(), "Week".into(), "Day".into(), "Agenda".into()],
            idx,
            |i| Msg::SetMode([Mode::Month, Mode::Week, Mode::Day, Mode::Agenda][i]),
        );
        col = col.push(
            row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .flex(1, seg.el())
                .item(
                    Size::Auto,
                    icon_button(Icon::Hero("cloud"), Msg::OpenAccounts).el(),
                )
                .el(),
        );
        let nav = row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .item(Size::Auto, icon_button(Icon::Back, Msg::Prev).el())
            .flex(1, label(self.period_title(), TITLE).lines(1).center().el())
            .item(Size::Auto, quiet("Today", Msg::Today).el())
            .item(Size::Auto, icon_button(Icon::Forward, Msg::Next).el());
        col = col.push(nav.el());
        let events = std::mem::take(&mut self.merged);
        let content: El<Msg> = match self.mode {
            Mode::Month => self.month_el(&events),
            Mode::Week => self.week_el(&events),
            Mode::Day => self.day_el(&events),
            Mode::Agenda => self.agenda_el(&events),
        };
        self.merged = events;
        col = col.flex(1, content);
        if let Some(n) = &self.notice {
            col = col.push(label(n.clone(), CAPTION).lines(2).center().el());
        }
        let status = self.remote.status_line(self.syncing(), self.now, &self.tz);
        if let Some(s) = &status {
            col = col.push(label(s.clone(), CAPTION).lines(1).center().el());
        }
        if let Some(p) = &self.probe {
            let mut p = p.borrow_mut();
            p.screen = "browse";
            p.event_count = self.merged.len();
            p.banner = self.banner.len();
            p.status = status.unwrap_or_default();
            p.notice = self.notice.clone().unwrap_or_default();
        }
        app_frame(cx, "Calendar", Msg::Close, col.el())
    }

    fn month_el(&self, events: &[Event]) -> El<Msg> {
        let mv = month_view(
            events,
            self.cursor.year,
            self.cursor.month,
            self.today,
            &self.cfg,
            &self.tz,
        );
        if let Some(p) = &self.probe {
            p.borrow_mut().month = mv
                .weeks
                .iter()
                .flatten()
                .filter(|c| c.in_month)
                .map(|c| (c.date, c.events.len()))
                .collect();
        }
        let mut hdr = row(vec![]).gap(4);
        for w in mv.headers {
            hdr = hdr.flex(1, label(w.short_name(), CAPTION).center().el());
        }
        let mut col = column(vec![]).gap(4).fixed(26, hdr.el());
        for week in mv.weeks.iter() {
            let mut r = row(vec![]).gap(4).cross(Cross::Stretch);
            for cell in week {
                r = r.flex(
                    1,
                    MonthTile {
                        day: cell.date.day,
                        in_month: cell.in_month,
                        today: cell.is_today,
                        selected: cell.date == self.cursor,
                        events: cell.events.len(),
                        marks: cell
                            .events
                            .iter()
                            .take(3)
                            .map(|o| mark_for(o.cal))
                            .collect(),
                        on_tap: Msg::PickDay(cell.date),
                        r: Default::default(),
                    }
                    .el(),
                );
            }
            col = col.flex(1, r.el());
        }
        col.el()
    }

    fn week_el(&self, events: &[Event]) -> El<Msg> {
        let wv = week_view(events, self.cursor, self.today, &self.cfg, &self.tz);
        let multi = self.multi();
        let mut col = column(vec![]);
        for cell in wv.days.iter() {
            let n = cell.events.len();
            let mut lines: Vec<(Option<marks::Mark>, String)> = cell
                .events
                .iter()
                .take(if n > 3 { 2 } else { 3 })
                .map(|o| (multi.then(|| mark_for(o.cal)), occ_line(o, cell.date)))
                .collect();
            if n > 3 {
                lines.push((None, format!("+{} more", n - 2)));
            }
            col = col.flex(
                1,
                WeekRow {
                    weekday: cell.date.weekday().short_name(),
                    day: cell.date.day,
                    today: cell.is_today,
                    selected: cell.date == self.cursor,
                    lines,
                    on_tap: Msg::PickDay(cell.date),
                    r: Default::default(),
                }
                .el(),
            );
        }
        col.el()
    }

    /// One tappable event row with its calendar mark and (with several calendars) name.
    fn event_row(
        &self,
        cal: u32,
        uid: &str,
        title: String,
        mut sub: String,
        last: bool,
    ) -> El<Msg> {
        let multi = self.multi();
        if multi {
            sub.push_str(" \u{b7} ");
            sub.push_str(&self.remote.name_of(cal));
        }
        let mut r = list_row(title)
            .subtitle(sub)
            .trailing(Trailing::Chevron)
            .on_tap(Msg::OpenEvent(cal, uid.to_string()));
        if multi {
            r = r.leading(mark_view(cal).el());
        }
        if last {
            r = r.no_divider();
        }
        r.el()
    }

    fn day_el(&mut self, events: &[Event]) -> El<Msg> {
        let dv = day_view(events, self.cursor, self.today, &self.cfg, &self.tz);
        let mut items: Vec<(u32, String, String, String)> = Vec::new();
        for o in &dv.all_day {
            items.push((
                o.cal,
                o.uid.clone(),
                title_of(o),
                sub_line(o, "All day".into()),
            ));
        }
        for t in &dv.timed {
            let a = hm(t.from_secs);
            let when = if t.to_secs > t.from_secs {
                format!("{a} - {}", hm(t.to_secs))
            } else {
                a
            };
            items.push((
                t.occ.cal,
                t.occ.uid.clone(),
                title_of(&t.occ),
                sub_line(&t.occ, when),
            ));
        }
        if let Some(p) = &self.probe {
            p.borrow_mut().day = items.iter().map(|i| i.2.clone()).collect();
        }
        let (range, pages) = page_range(items.len(), DAY_ITEMS_PER_PAGE, self.day_page);
        self.day_page = self.day_page.min(pages - 1);
        let mut list = column(vec![]);
        if items.is_empty() {
            list = list.flex(
                1,
                center(label("Nothing planned.", BODY.color(INK_2)).el()).el(),
            );
        } else {
            let slice = &items[range];
            for (k, (cal, uid, title, sub)) in slice.iter().enumerate() {
                list = list.push(self.event_row(
                    *cal,
                    uid,
                    title.clone(),
                    sub.clone(),
                    k + 1 == slice.len(),
                ));
            }
            list = list.spacer();
        }
        let mut col = column(vec![]).gap(S).flex(1, list.el());
        if pages > 1 {
            col = col.push(pager(self.day_page, pages, Msg::PagePrev, Msg::PageNext).el());
        }
        col = col.push(primary("Add event", Msg::NewEvent).icon(Icon::Plus).el());
        col.el()
    }

    fn agenda_el(&mut self, events: &[Event]) -> El<Msg> {
        let rows = agenda::build(events, self.cursor, AGENDA_DAYS, self.today, &self.tz);
        let heights: Vec<u32> = rows.iter().map(Row::height).collect();
        let pages = paginate(&heights, PAGE_BUDGET, &|i| {
            matches!(rows[i], Row::Heading(_))
        });
        self.day_page = self.day_page.min(pages.len() - 1);
        let range = pages[self.day_page].clone();
        if let Some(p) = &self.probe {
            p.borrow_mut().agenda = rows
                .iter()
                .filter_map(|r| match r {
                    Row::Item { title, cal, .. } => {
                        Some(format!("{title} [{}]", self.remote.name_of(*cal)))
                    }
                    _ => None,
                })
                .collect();
        }
        let mut list = column(vec![]);
        if rows.is_empty() {
            list = list.flex(
                1,
                center(label("Nothing planned.", BODY.color(INK_2)).el()).el(),
            );
        } else {
            for (k, r) in rows[range.clone()].iter().enumerate() {
                let last = k + 1 + range.start == range.end;
                match r {
                    Row::Heading(h) => {
                        list = list.fixed(
                            HEADING_H,
                            row(vec![])
                                .padding(Insets::new(S + 8, 0, 0, 0))
                                .flex(1, label(h.clone(), LABEL).lines(1).el())
                                .el(),
                        );
                    }
                    Row::Item {
                        cal,
                        uid,
                        title,
                        sub,
                    } => {
                        list =
                            list.push(self.event_row(*cal, uid, title.clone(), sub.clone(), last));
                    }
                }
            }
            list = list.spacer();
        }
        let mut col = column(vec![]).gap(S).flex(1, list.el());
        if pages.len() > 1 {
            col = col.push(pager(self.day_page, pages.len(), Msg::PagePrev, Msg::PageNext).el());
        }
        col.el()
    }
}
