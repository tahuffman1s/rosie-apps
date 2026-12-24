//! Agenda: a paged list of upcoming occurrences from a start day, with day headings.
//! Also the shared page packer (`paginate`) used by the accounts screen.

use super::{hm, sub_line, title_of, MONTHS};
use crate::civil::Date;
use crate::event::Event;
use crate::expand::expand_all;
use crate::tz::Tz;
use std::ops::Range;

/// How many days ahead the agenda looks.
pub const AGENDA_DAYS: i64 = 60;
pub const HEADING_H: u32 = 48;
pub const ITEM_H: u32 = 96;
/// Pixel budget of one agenda page (between the nav row and the pager).
pub const PAGE_BUDGET: u32 = 820;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Heading(String),
    Item {
        cal: u32,
        uid: String,
        title: String,
        sub: String,
    },
}

impl Row {
    pub fn height(&self) -> u32 {
        match self {
            Row::Heading(_) => HEADING_H,
            Row::Item { .. } => ITEM_H,
        }
    }
}

fn heading(d: Date, today: Date) -> String {
    let base = format!(
        "{} {} {}",
        d.weekday().short_name(),
        d.day,
        &MONTHS[d.month as usize - 1][..3]
    );
    match d.days() - today.days() {
        0 => format!("Today \u{b7} {base}"),
        1 => format!("Tomorrow \u{b7} {base}"),
        _ => base,
    }
}

/// Occurrences of the next `days` days from `from`, grouped by day. A multi-day event is
/// listed on its first day in the window only.
pub fn build(events: &[Event], from: Date, days: i64, today: Date, tz: &Tz) -> Vec<Row> {
    let occ = expand_all(events, from.midnight(), from.add_days(days).midnight(), tz);
    let mut rows = vec![];
    let mut cur: Option<Date> = None;
    for o in &occ {
        let day = o.start.date().max(from);
        if cur != Some(day) {
            cur = Some(day);
            rows.push(Row::Heading(heading(day, today)));
        }
        let when = if o.all_day {
            "All day".to_string()
        } else {
            let (a, b) = (o.start.secs_of_day(), o.end.secs_of_day());
            if o.end > o.start && o.end.date() == o.start.date() {
                format!("{} - {}", hm(a), hm(b))
            } else {
                hm(a)
            }
        };
        let sub = sub_line(o, when);
        rows.push(Row::Item {
            cal: o.cal,
            uid: o.uid.clone(),
            title: title_of(o),
            sub,
        });
    }
    rows
}

/// Split rows (by height) into pages of at most `budget` px. A row for which
/// `keep_with_next` is true is never left alone at the end of a page. Always returns at
/// least one (possibly empty) page.
pub fn paginate(
    heights: &[u32],
    budget: u32,
    keep_with_next: &dyn Fn(usize) -> bool,
) -> Vec<Range<usize>> {
    let mut pages = vec![];
    let (mut start, mut used) = (0usize, 0u32);
    let mut i = 0;
    while i < heights.len() {
        if used + heights[i] > budget && i > start {
            let mut end = i;
            while end > start + 1 && keep_with_next(end - 1) {
                end -= 1;
            }
            pages.push(start..end);
            start = end;
            used = heights[start..i].iter().sum();
            continue;
        }
        used += heights[i];
        i += 1;
    }
    pages.push(start..heights.len());
    pages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::civil::Ndt;
    use crate::event::{Event, When};

    fn ev(uid: &str, d: Date, h: u32) -> Event {
        let mut e = Event::new(uid, When::Floating(Ndt::from_parts(d, h, 0, 0)), None);
        e.uid = uid.into();
        e.summary = uid.into();
        e
    }

    #[test]
    fn groups_by_day_in_order() {
        let d = Date::ymd(2026, 12, 8);
        let evs = vec![ev("b", d.add_days(2), 9), ev("a", d, 10), ev("c", d, 8)];
        let rows = build(&evs, d, 60, d, &Tz::fixed(0));
        let kinds: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Heading(h) => format!("H:{h}"),
                Row::Item { title, .. } => title.clone(),
            })
            .collect();
        assert_eq!(
            kinds,
            ["H:Today \u{b7} Tue 8 Dec", "c", "a", "H:Thu 10 Dec", "b"]
        );
    }

    #[test]
    fn pages_do_not_end_on_a_heading() {
        let h = [48, 96, 96, 48, 96, 96];
        let pages = paginate(&h, 250, &|i| i == 0 || i == 3);
        assert_eq!(pages, vec![0..3, 3..6]);
        assert_eq!(paginate(&[], 100, &|_| false), vec![0..0]);
        // a single oversized row still gets a page
        assert_eq!(paginate(&[500, 10], 100, &|_| false), vec![0..1, 1..2]);
    }
}
