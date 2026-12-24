//! Expansion performance: thousands of events, a thousand of them recurring with
//! TZIDs, for one month and one week. The bound is generous (debug build).

use rosie_calendar::civil::{Date, Ndt};
use rosie_calendar::{expand_all, month_view, week_view, Calendar, Event, Tz, ViewConfig};
use std::time::Instant;

fn corpus() -> Vec<Event> {
    let zones = [
        "Europe/Paris",
        "America/New_York",
        "W. Europe Standard Time",
        "Asia/Tokyo",
        "Australia/Sydney",
        "Nowhere/Unknown",
    ];
    let mut text = String::from("BEGIN:VCALENDAR\nVERSION:2.0\n");
    for i in 0..5000u32 {
        let (m, d) = (1 + i % 12, 1 + i % 28);
        let z = zones[i as usize % zones.len()];
        let h = 6 + i % 12;
        let body = if i < 1000 {
            // recurring weekly / monthly with a TZID (some with BYDAY / BYSETPOS / COUNT / EXDATE)
            let rule = match i % 5 {
                0 => "FREQ=WEEKLY;BYDAY=MO,WE,FR".to_string(),
                1 => format!("FREQ=MONTHLY;BYDAY=-1FR;COUNT={}", 20 + i % 30),
                2 => "FREQ=WEEKLY;INTERVAL=2".to_string(),
                3 => "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1".to_string(),
                _ => format!("FREQ=MONTHLY;BYMONTHDAY={d}"),
            };
            format!(
                "DTSTART;TZID={z}:2025{m:02}{d:02}T{h:02}0000\nDTEND;TZID={z}:2025{m:02}{d:02}T{:02}3000\nRRULE:{rule}\nEXDATE;TZID={z}:2026{m:02}{d:02}T{h:02}0000",
                h + 1
            )
        } else {
            match i % 4 {
                0 => format!("DTSTART;TZID={z}:2026{m:02}{d:02}T{h:02}0000\nDTEND;TZID={z}:2026{m:02}{d:02}T{:02}0000", h + 1),
                1 => format!("DTSTART:2026{m:02}{d:02}T{h:02}0000Z\nDURATION:PT1H"),
                2 => format!("DTSTART;VALUE=DATE:2026{m:02}{d:02}"),
                _ => format!("DTSTART:2026{m:02}{d:02}T{h:02}3000"),
            }
        };
        text.push_str(&format!(
            "BEGIN:VEVENT\nUID:perf-{i}@example.org\nSUMMARY:Event {i}\n{body}\nEND:VEVENT\n"
        ));
    }
    text.push_str("END:VCALENDAR\n");
    Calendar::parse(&text).unwrap().events().cloned().collect()
}

#[test]
fn five_thousand_events_expand_quickly() {
    let evs = corpus();
    assert_eq!(evs.len(), 5000);
    let tz = Tz::iana_in("Europe/Paris", None).unwrap();
    // warm the zone cache like a running app would
    let _ = expand_all(
        &evs,
        Date::ymd(2026, 6, 1).midnight(),
        Date::ymd(2026, 6, 2).midnight(),
        &tz,
    );

    let t = Instant::now();
    let month = expand_all(
        &evs,
        Date::ymd(2026, 6, 1).midnight(),
        Date::ymd(2026, 7, 1).midnight(),
        &tz,
    );
    let t_month = t.elapsed();
    let t = Instant::now();
    let week = expand_all(
        &evs,
        Date::ymd(2026, 6, 8).midnight(),
        Date::ymd(2026, 6, 15).midnight(),
        &tz,
    );
    let t_week = t.elapsed();
    println!(
        "expand: month {} occurrences in {:?}, week {} occurrences in {:?}",
        month.len(),
        t_month,
        week.len(),
        t_week
    );
    assert!(
        month.len() > 800 && week.len() > 100,
        "{} {}",
        month.len(),
        week.len()
    );
    assert!(t_month.as_millis() < 1000, "month took {t_month:?}");
    assert!(t_week.as_millis() < 1000, "week took {t_week:?}");

    // the view models the UI draws (month grid = 6 weeks of expansion)
    let t = Instant::now();
    let mv = month_view(
        &evs,
        2026,
        6,
        Date::ymd(2026, 6, 10),
        &ViewConfig::default(),
        &tz,
    );
    let wv = week_view(
        &evs,
        Date::ymd(2026, 6, 10),
        Date::ymd(2026, 6, 10),
        &ViewConfig::default(),
        &tz,
    );
    let t_views = t.elapsed();
    println!("views: month grid + week in {t_views:?}");
    assert!(mv.weeks.iter().flatten().any(|c| !c.events.is_empty()));
    assert!(wv.days.iter().any(|c| !c.events.is_empty()));
    assert!(t_views.as_millis() < 2000, "views took {t_views:?}");

    // sanity: output is sorted
    assert!(month.windows(2).all(|w| w[0].start <= w[1].start));
    let _ = Ndt(0);
}
