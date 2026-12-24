//! Known-answer recurrence tests: RFC 5545 section 3.8.5.3 examples (in floating wall
//! time so they do not depend on 1997 DST rules), leap years, DST transitions,
//! EXDATE/RECURRENCE-ID/RDATE handling and bounds.

use rosie_calendar::civil::{Date, Ndt};
use rosie_calendar::{expand_all, Calendar, Event, Tz};
use std::time::Instant;

fn events(body: &str) -> Vec<Event> {
    let text = format!("BEGIN:VCALENDAR\nVERSION:2.0\n{body}\nEND:VCALENDAR\n");
    Calendar::parse(&text).unwrap().events().cloned().collect()
}

fn vevent(lines: &str) -> String {
    format!("BEGIN:VEVENT\nUID:t@example.org\nSUMMARY:t\n{lines}\nEND:VEVENT")
}

fn day(y: i32, m: u8, d: u8) -> Ndt {
    Date::ymd(y, m, d).midnight()
}

fn fmt(t: Ndt) -> String {
    let (h, m, _) = t.hms();
    let d = t.date();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        d.year, d.month, d.day, h, m
    )
}

/// Local start times of every occurrence in [from, to), as "YYYY-MM-DD HH:MM".
fn run(body: &str, tz: &Tz, from: Ndt, to: Ndt) -> Vec<String> {
    expand_all(&events(body), from, to, tz)
        .iter()
        .map(|o| fmt(o.start))
        .collect()
}

/// Dates only ("YYYY-MM-DD").
fn dates(lines: &str, from: Ndt, to: Ndt) -> Vec<String> {
    run(&vevent(lines), &Tz::fixed(0), from, to)
        .into_iter()
        .map(|s| s[..10].to_string())
        .collect()
}

fn wide(lines: &str) -> Vec<String> {
    dates(lines, day(1990, 1, 1), day(2060, 1, 1))
}

fn d(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn paris() -> Tz {
    Tz::iana_in("Europe/Paris", None).unwrap()
}
fn ny() -> Tz {
    Tz::iana_in("America/New_York", None).unwrap()
}

// ------------------------------------------------------------------ RFC 5545 examples

#[test]
fn rfc_daily_for_10() {
    let r = wide("DTSTART:19970902T090000\nRRULE:FREQ=DAILY;COUNT=10");
    assert_eq!(
        r,
        d(&[
            "1997-09-02",
            "1997-09-03",
            "1997-09-04",
            "1997-09-05",
            "1997-09-06",
            "1997-09-07",
            "1997-09-08",
            "1997-09-09",
            "1997-09-10",
            "1997-09-11"
        ])
    );
}

#[test]
fn rfc_every_other_day() {
    let r = dates(
        "DTSTART:19970902T090000\nRRULE:FREQ=DAILY;INTERVAL=2",
        day(1997, 9, 1),
        day(1997, 9, 13),
    );
    assert_eq!(
        r,
        d(&[
            "1997-09-02",
            "1997-09-04",
            "1997-09-06",
            "1997-09-08",
            "1997-09-10",
            "1997-09-12"
        ])
    );
}

#[test]
fn rfc_every_10_days_5_times() {
    assert_eq!(
        wide("DTSTART:19970902T090000\nRRULE:FREQ=DAILY;INTERVAL=10;COUNT=5"),
        d(&[
            "1997-09-02",
            "1997-09-12",
            "1997-09-22",
            "1997-10-02",
            "1997-10-12"
        ])
    );
}

#[test]
fn rfc_weekly_until() {
    let r = wide("DTSTART:19970902T090000\nRRULE:FREQ=WEEKLY;UNTIL=19971224T000000Z");
    assert_eq!(r.len(), 17);
    assert_eq!(r[0], "1997-09-02");
    assert_eq!(r[16], "1997-12-23");
}

#[test]
fn rfc_every_other_week_mo_we_fr() {
    let r = wide("DTSTART:19970901T090000\nRRULE:FREQ=WEEKLY;INTERVAL=2;UNTIL=19971224T000000Z;WKST=SU;BYDAY=MO,WE,FR");
    assert_eq!(
        r,
        d(&[
            "1997-09-01",
            "1997-09-03",
            "1997-09-05",
            "1997-09-15",
            "1997-09-17",
            "1997-09-19",
            "1997-09-29",
            "1997-10-01",
            "1997-10-03",
            "1997-10-13",
            "1997-10-15",
            "1997-10-17",
            "1997-10-27",
            "1997-10-29",
            "1997-10-31",
            "1997-11-10",
            "1997-11-12",
            "1997-11-14",
            "1997-11-24",
            "1997-11-26",
            "1997-11-28",
            "1997-12-08",
            "1997-12-10",
            "1997-12-12",
            "1997-12-22",
        ])
    );
}

#[test]
fn rfc_monthly_first_friday() {
    assert_eq!(
        wide("DTSTART:19970905T090000\nRRULE:FREQ=MONTHLY;COUNT=10;BYDAY=1FR"),
        d(&[
            "1997-09-05",
            "1997-10-03",
            "1997-11-07",
            "1997-12-05",
            "1998-01-02",
            "1998-02-06",
            "1998-03-06",
            "1998-04-03",
            "1998-05-01",
            "1998-06-05"
        ])
    );
}

#[test]
fn rfc_monthly_first_and_last_sunday() {
    assert_eq!(
        wide("DTSTART:19970907T090000\nRRULE:FREQ=MONTHLY;COUNT=10;BYDAY=1SU,-1SU"),
        d(&[
            "1997-09-07",
            "1997-09-28",
            "1997-10-05",
            "1997-10-26",
            "1997-11-02",
            "1997-11-30",
            "1997-12-07",
            "1997-12-28",
            "1998-01-04",
            "1998-01-25"
        ])
    );
}

#[test]
fn rfc_monthly_second_to_last_monday() {
    assert_eq!(
        wide("DTSTART:19970922T090000\nRRULE:FREQ=MONTHLY;COUNT=6;BYDAY=-2MO"),
        d(&[
            "1997-09-22",
            "1997-10-20",
            "1997-11-17",
            "1997-12-22",
            "1998-01-19",
            "1998-02-16"
        ])
    );
}

#[test]
fn rfc_monthly_third_to_last_and_last_day() {
    assert_eq!(
        dates(
            "DTSTART:19970928T090000\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-3",
            day(1997, 9, 1),
            day(1998, 3, 1)
        ),
        d(&[
            "1997-09-28",
            "1997-10-29",
            "1997-11-28",
            "1997-12-29",
            "1998-01-29",
            "1998-02-26"
        ])
    );
    assert_eq!(
        dates(
            "DTSTART:19970930T090000\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1",
            day(1997, 9, 1),
            day(1998, 4, 1)
        ),
        d(&[
            "1997-09-30",
            "1997-10-31",
            "1997-11-30",
            "1997-12-31",
            "1998-01-31",
            "1998-02-28",
            "1998-03-31"
        ])
    );
}

#[test]
fn rfc_monthly_2nd_and_15th() {
    assert_eq!(
        wide("DTSTART:19970902T090000\nRRULE:FREQ=MONTHLY;COUNT=10;BYMONTHDAY=2,15"),
        d(&[
            "1997-09-02",
            "1997-09-15",
            "1997-10-02",
            "1997-10-15",
            "1997-11-02",
            "1997-11-15",
            "1997-12-02",
            "1997-12-15",
            "1998-01-02",
            "1998-01-15"
        ])
    );
}

#[test]
fn rfc_yearly_in_june_and_july() {
    assert_eq!(
        wide("DTSTART:19970610T090000\nRRULE:FREQ=YEARLY;COUNT=10;BYMONTH=6,7"),
        d(&[
            "1997-06-10",
            "1997-07-10",
            "1998-06-10",
            "1998-07-10",
            "1999-06-10",
            "1999-07-10",
            "2000-06-10",
            "2000-07-10",
            "2001-06-10",
            "2001-07-10"
        ])
    );
}

#[test]
fn rfc_every_friday_the_13th() {
    let r = dates(
        "DTSTART:19970902T090000\nEXDATE:19970902T090000\nRRULE:FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13",
        day(1997, 1, 1),
        day(2001, 1, 1),
    );
    assert_eq!(
        r,
        d(&[
            "1998-02-13",
            "1998-03-13",
            "1998-11-13",
            "1999-08-13",
            "2000-10-13"
        ])
    );
}

#[test]
fn rfc_first_saturday_following_first_sunday() {
    assert_eq!(
        wide("DTSTART:19970913T090000\nRRULE:FREQ=MONTHLY;COUNT=10;BYDAY=SA;BYMONTHDAY=7,8,9,10,11,12,13"),
        d(&["1997-09-13", "1997-10-11", "1997-11-08", "1997-12-13", "1998-01-10", "1998-02-07", "1998-03-07", "1998-04-11", "1998-05-09", "1998-06-13"])
    );
}

#[test]
fn rfc_us_presidential_election_day() {
    assert_eq!(
        dates("DTSTART:19961105T090000\nRRULE:FREQ=YEARLY;INTERVAL=4;BYMONTH=11;BYDAY=TU;BYMONTHDAY=2,3,4,5,6,7,8", day(1996, 1, 1), day(2005, 1, 1)),
        d(&["1996-11-05", "2000-11-07", "2004-11-02"])
    );
}

#[test]
fn rfc_bysetpos_third_of_tue_wed_thu_and_weekdays() {
    assert_eq!(
        wide("DTSTART:19970904T090000\nRRULE:FREQ=MONTHLY;COUNT=3;BYDAY=TU,WE,TH;BYSETPOS=3"),
        d(&["1997-09-04", "1997-10-07", "1997-11-06"])
    );
    assert_eq!(
        dates(
            "DTSTART:19970929T090000\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-2",
            day(1997, 9, 1),
            day(1998, 3, 1)
        ),
        d(&[
            "1997-09-29",
            "1997-10-30",
            "1997-11-27",
            "1997-12-30",
            "1998-01-29",
            "1998-02-26"
        ])
    );
    // Outlook's "last weekday of the month"
    assert_eq!(
        dates(
            "DTSTART:19970930T090000\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
            day(1997, 9, 1),
            day(1998, 3, 1)
        ),
        d(&[
            "1997-09-30",
            "1997-10-31",
            "1997-11-28",
            "1997-12-31",
            "1998-01-30",
            "1998-02-27"
        ])
    );
}

#[test]
fn rfc_wkst_changes_the_result() {
    assert_eq!(
        wide("DTSTART:19970805T090000\nRRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO"),
        d(&["1997-08-05", "1997-08-10", "1997-08-19", "1997-08-24"])
    );
    assert_eq!(
        wide("DTSTART:19970805T090000\nRRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU"),
        d(&["1997-08-05", "1997-08-17", "1997-08-19", "1997-08-31"])
    );
}

#[test]
fn rfc_yearly_every_20th_monday_and_yearly_byday_ordinals() {
    assert_eq!(
        wide("DTSTART:19970519T090000\nRRULE:FREQ=YEARLY;COUNT=3;BYDAY=20MO"),
        d(&["1997-05-19", "1998-05-18", "1999-05-17"])
    );
    // plain weekdays in a yearly rule without BYMONTH: every Monday of the year
    let r = dates(
        "DTSTART:20260105T090000\nRRULE:FREQ=YEARLY;BYDAY=MO;COUNT=60",
        day(2026, 1, 1),
        day(2027, 12, 31),
    );
    assert_eq!(r.len(), 60);
    assert_eq!(r[1], "2026-01-12");
    // BYMONTHDAY without BYMONTH applies to every month
    let r = dates(
        "DTSTART:20260101T090000\nRRULE:FREQ=YEARLY;BYMONTHDAY=1,15",
        day(2026, 1, 1),
        day(2027, 1, 1),
    );
    assert_eq!(r.len(), 24);
    assert_eq!(&r[..3], &["2026-01-01", "2026-01-15", "2026-02-01"]);
    // last Friday of the year
    assert_eq!(
        dates(
            "DTSTART:20261225T090000\nRRULE:FREQ=YEARLY;BYDAY=-1FR",
            day(2026, 1, 1),
            day(2029, 1, 1)
        ),
        d(&["2026-12-25", "2027-12-31", "2028-12-29"])
    );
}

#[test]
fn unsupported_parts_show_only_the_first_instance() {
    assert_eq!(
        wide("DTSTART:19970519T090000\nRRULE:FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO"),
        d(&["1997-05-19"])
    );
    assert_eq!(
        wide("DTSTART:19970519T090000\nRRULE:FREQ=YEARLY;BYYEARDAY=1,100,200"),
        d(&["1997-05-19"])
    );
    assert_eq!(
        wide("DTSTART:19970519T090000\nRRULE:FREQ=HOURLY;COUNT=5"),
        d(&["1997-05-19"])
    );
    // still written back
    let ev = events(&vevent(
        "DTSTART:19970519T090000\nRRULE:FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO",
    ));
    assert!(Calendar {
        props: vec![],
        items: ev
            .into_iter()
            .map(|e| rosie_calendar::event::Item::Event(Box::new(e)))
            .collect()
    }
    .to_ics()
    .contains("BYWEEKNO=20"));
}

// ------------------------------------------------------------------ leap years

#[test]
fn feb_29_only_in_leap_years_and_31st_skips_short_months() {
    assert_eq!(
        dates(
            "DTSTART;VALUE=DATE:20240229\nRRULE:FREQ=YEARLY",
            day(2024, 1, 1),
            day(2038, 1, 1)
        ),
        d(&["2024-02-29", "2028-02-29", "2032-02-29", "2036-02-29"])
    );
    assert_eq!(
        dates(
            "DTSTART:20260131T090000\nRRULE:FREQ=MONTHLY",
            day(2026, 1, 1),
            day(2027, 1, 1)
        ),
        d(&[
            "2026-01-31",
            "2026-03-31",
            "2026-05-31",
            "2026-07-31",
            "2026-08-31",
            "2026-10-31",
            "2026-12-31"
        ])
    );
    // century rule
    assert_eq!(
        dates(
            "DTSTART;VALUE=DATE:19960229\nRRULE:FREQ=YEARLY;COUNT=4",
            day(1990, 1, 1),
            day(2100, 1, 1)
        ),
        d(&["1996-02-29", "2000-02-29", "2004-02-29", "2008-02-29"])
    );
}

// ------------------------------------------------------------------ time zones and DST

const PARIS_WEEKLY: &str = "DTSTART;TZID=Europe/Paris:20260302T090000\nDTEND;TZID=Europe/Paris:20260302T100000\nRRULE:FREQ=WEEKLY;BYDAY=MO";

fn mondays(body_lines: &str, tz: &Tz) -> Vec<String> {
    run(&vevent(body_lines), tz, day(2026, 2, 28), day(2026, 11, 8))
}

fn pick(all: &[String], dates: &[&str]) -> Vec<String> {
    all.iter()
        .filter(|s| dates.contains(&&s[..10]))
        .cloned()
        .collect()
}

#[test]
fn weekly_paris_meeting_stays_at_nine_in_paris() {
    let all = mondays(PARIS_WEEKLY, &paris());
    assert_eq!(all.len(), 36);
    assert!(all.iter().all(|s| s.ends_with("09:00")), "{all:?}");
}

#[test]
fn weekly_paris_meeting_shifts_for_a_new_york_device() {
    let all = mondays(PARIS_WEEKLY, &ny());
    assert_eq!(
        pick(
            &all,
            &[
                "2026-03-02",
                "2026-03-09",
                "2026-03-23",
                "2026-03-30",
                "2026-10-26",
                "2026-11-02"
            ]
        ),
        d(&[
            "2026-03-02 03:00",
            "2026-03-09 04:00",
            "2026-03-23 04:00",
            "2026-03-30 03:00",
            "2026-10-26 04:00",
            "2026-11-02 03:00"
        ])
    );
    // the end follows the start by one hour
    let occ = expand_all(
        &events(&vevent(PARIS_WEEKLY)),
        day(2026, 3, 9),
        day(2026, 3, 10),
        &ny(),
    );
    assert_eq!(occ.len(), 1);
    assert_eq!(occ[0].end.0 - occ[0].start.0, 3600);
}

#[test]
fn spring_forward_gap_moves_forward() {
    let r = run(&vevent("DTSTART;TZID=America/New_York:20260308T023000\nDTEND;TZID=America/New_York:20260308T033000"), &ny(), day(2026, 3, 8), day(2026, 3, 9));
    assert_eq!(r, d(&["2026-03-08 03:30"]));
    let r = run(
        &vevent("DTSTART;TZID=America/New_York:20260307T023000\nRRULE:FREQ=DAILY;COUNT=3"),
        &ny(),
        day(2026, 3, 7),
        day(2026, 3, 10),
    );
    assert_eq!(
        r,
        d(&["2026-03-07 02:30", "2026-03-08 03:30", "2026-03-09 02:30"])
    );
}

#[test]
fn fall_back_overlap_takes_the_first_occurrence() {
    // 01:30 on 2026-11-01 is EDT (05:30Z) the first time; shown in Paris at 06:30.
    let r = run(
        &vevent("DTSTART;TZID=America/New_York:20261101T013000"),
        &paris(),
        day(2026, 11, 1),
        day(2026, 11, 2),
    );
    assert_eq!(r, d(&["2026-11-01 06:30"]));
}

#[test]
fn utc_events_are_displayed_in_the_device_zone() {
    let one = vevent("DTSTART:20260701T120000Z");
    assert_eq!(
        run(&one, &paris(), day(2026, 7, 1), day(2026, 7, 2)),
        d(&["2026-07-01 14:00"])
    );
    assert_eq!(
        run(
            &vevent("DTSTART:20260115T120000Z"),
            &paris(),
            day(2026, 1, 15),
            day(2026, 1, 16)
        ),
        d(&["2026-01-15 13:00"])
    );
    assert_eq!(
        run(&one, &ny(), day(2026, 7, 1), day(2026, 7, 2)),
        d(&["2026-07-01 08:00"])
    );
    // a UTC-anchored daily rule keeps its UTC time: 12:00Z is 13:00 then 14:00 in Paris
    let daily = vevent("DTSTART:20260324T120000Z\nRRULE:FREQ=DAILY;COUNT=8");
    let r = run(&daily, &paris(), day(2026, 3, 24), day(2026, 4, 3));
    assert_eq!(r[0], "2026-03-24 13:00");
    assert_eq!(r[5], "2026-03-29 14:00");
}

#[test]
fn floating_and_all_day_stay_in_wall_time() {
    let r = run(
        &vevent("DTSTART:20260325T090000\nRRULE:FREQ=DAILY;COUNT=7"),
        &ny(),
        day(2026, 3, 25),
        day(2026, 4, 5),
    );
    assert!(r.iter().all(|s| s.ends_with("09:00")));
    let occ = expand_all(
        &events(&vevent(
            "DTSTART;VALUE=DATE:20260328\nRRULE:FREQ=DAILY;COUNT=4",
        )),
        day(2026, 3, 1),
        day(2026, 5, 1),
        &paris(),
    );
    assert_eq!(occ.len(), 4);
    assert!(occ
        .iter()
        .all(|o| o.all_day && o.start.hms() == (0, 0, 0) && o.end.0 - o.start.0 == 86400));
}

#[test]
fn exdate_matches_by_instant_and_may_carry_its_own_tzid() {
    let body = format!(
        "{PARIS_WEEKLY}\nEXDATE;TZID=Europe/Paris:20260309T090000\nEXDATE:20260316T080000Z\nEXDATE;TZID=America/New_York:20260323T040000"
    );
    let all = mondays(&body, &paris());
    assert_eq!(all.len(), 33);
    assert!(pick(&all, &["2026-03-09", "2026-03-16", "2026-03-23"]).is_empty());
    assert_eq!(pick(&all, &["2026-03-02", "2026-03-30"]).len(), 2);
    // EXDATE with VALUE=DATE removes the whole day's instance
    let body = format!("{PARIS_WEEKLY}\nEXDATE;VALUE=DATE:20260302");
    assert_eq!(mondays(&body, &paris()).len(), 35);
}

#[test]
fn recurrence_id_override_moves_an_instance() {
    let body = format!(
        "{PARIS_WEEKLY}\nEND:VEVENT\nBEGIN:VEVENT\nUID:t@example.org\nSUMMARY:moved\nRECURRENCE-ID;TZID=Europe/Paris:20260309T090000\nDTSTART;TZID=Europe/Paris:20260310T140000\nDTEND;TZID=Europe/Paris:20260310T150000"
    );
    let ev = events(&format!(
        "BEGIN:VEVENT\nUID:t@example.org\nSUMMARY:t\n{body}\nEND:VEVENT"
    ));
    assert_eq!(ev.len(), 2);
    let occ = expand_all(&ev, day(2026, 3, 1), day(2026, 3, 20), &paris());
    let starts: Vec<String> = occ.iter().map(|o| fmt(o.start)).collect();
    assert_eq!(
        starts,
        d(&["2026-03-02 09:00", "2026-03-10 14:00", "2026-03-16 09:00"])
    );
    assert_eq!(occ[1].summary, "moved");
    assert_eq!(fmt(occ[1].recurrence_start), "2026-03-09 09:00");
    // the override is matched by instant even when written in UTC
    let utc_id = body.replace(
        "RECURRENCE-ID;TZID=Europe/Paris:20260309T090000",
        "RECURRENCE-ID:20260309T080000Z",
    );
    let ev = events(&format!(
        "BEGIN:VEVENT\nUID:t@example.org\nSUMMARY:t\n{utc_id}\nEND:VEVENT"
    ));
    assert_eq!(
        expand_all(&ev, day(2026, 3, 1), day(2026, 3, 20), &paris()).len(),
        3
    );
}

#[test]
fn cancelled_override_and_cancelled_master() {
    let body = format!(
        "{PARIS_WEEKLY}\nEND:VEVENT\nBEGIN:VEVENT\nUID:t@example.org\nSUMMARY:gone\nSTATUS:CANCELLED\nRECURRENCE-ID;TZID=Europe/Paris:20260309T090000\nDTSTART;TZID=Europe/Paris:20260309T090000"
    );
    let ev = events(&format!(
        "BEGIN:VEVENT\nUID:t@example.org\nSUMMARY:t\n{body}\nEND:VEVENT"
    ));
    let occ = expand_all(&ev, day(2026, 3, 1), day(2026, 3, 20), &paris());
    assert_eq!(
        occ.iter().map(|o| fmt(o.start)).collect::<Vec<_>>(),
        d(&["2026-03-02 09:00", "2026-03-16 09:00"])
    );
    // a cancelled master shows nothing
    let r = run(
        &vevent(&format!("{PARIS_WEEKLY}\nSTATUS:CANCELLED")),
        &paris(),
        day(2026, 3, 1),
        day(2026, 4, 1),
    );
    assert!(r.is_empty());
    let r = run(
        &vevent("DTSTART:20260301T100000Z\nSTATUS:cancelled"),
        &paris(),
        day(2026, 3, 1),
        day(2026, 4, 1),
    );
    assert!(r.is_empty());
}

#[test]
fn rdate_adds_instances_and_dedups() {
    let body = "DTSTART;TZID=Europe/Paris:20260302T090000\nRRULE:FREQ=WEEKLY;COUNT=2\nRDATE;TZID=Europe/Paris:20260325T150000,20260309T090000\nRDATE;VALUE=PERIOD:20260401T120000Z/20260401T140000Z\nRDATE;VALUE=DATE:20260415";
    let r = run(&vevent(body), &paris(), day(2026, 3, 1), day(2026, 5, 1));
    assert_eq!(
        r,
        d(&[
            "2026-03-02 09:00",
            "2026-03-09 09:00",
            "2026-03-25 15:00",
            "2026-04-01 14:00",
            "2026-04-15 00:00"
        ])
    );
    // an event with RDATE only: DTSTART plus the extra dates
    let r = run(
        &vevent("DTSTART:20260302T090000Z\nRDATE:20260310T090000Z"),
        &Tz::fixed(0),
        day(2026, 3, 1),
        day(2026, 4, 1),
    );
    assert_eq!(r, d(&["2026-03-02 09:00", "2026-03-10 09:00"]));
    // EXDATE removes RDATE instances as well
    let r = run(
        &vevent("DTSTART:20260302T090000Z\nRDATE:20260310T090000Z\nEXDATE:20260310T090000Z"),
        &Tz::fixed(0),
        day(2026, 3, 1),
        day(2026, 4, 1),
    );
    assert_eq!(r.len(), 1);
}

#[test]
fn count_and_until_with_tzid_versus_z() {
    // COUNT counts instances, in the event's zone
    let r = run(
        &vevent("DTSTART;TZID=Europe/Paris:20260302T090000\nRRULE:FREQ=WEEKLY;COUNT=3"),
        &ny(),
        day(2026, 1, 1),
        day(2027, 1, 1),
    );
    assert_eq!(r.len(), 3);
    // UNTIL in Z compares instants: Mar 16 09:00 Paris is 08:00Z
    let incl = run(
        &vevent(
            "DTSTART;TZID=Europe/Paris:20260302T090000\nRRULE:FREQ=WEEKLY;UNTIL=20260316T080000Z",
        ),
        &paris(),
        day(2026, 1, 1),
        day(2027, 1, 1),
    );
    assert_eq!(
        incl,
        d(&["2026-03-02 09:00", "2026-03-09 09:00", "2026-03-16 09:00"])
    );
    let excl = run(
        &vevent(
            "DTSTART;TZID=Europe/Paris:20260302T090000\nRRULE:FREQ=WEEKLY;UNTIL=20260316T075959Z",
        ),
        &paris(),
        day(2026, 1, 1),
        day(2027, 1, 1),
    );
    assert_eq!(excl.len(), 2);
    // a UNTIL date applies to the event-zone date
    let by_date = run(
        &vevent("DTSTART;TZID=Europe/Paris:20260302T230000\nRRULE:FREQ=DAILY;UNTIL=20260304"),
        &paris(),
        day(2026, 1, 1),
        day(2027, 1, 1),
    );
    assert_eq!(by_date.len(), 3);
    // UNTIL across the DST change of the event zone: weekly 09:00 until Oct 26 08:00Z
    let r = run(
        &vevent(
            "DTSTART;TZID=Europe/Paris:20260928T090000\nRRULE:FREQ=WEEKLY;UNTIL=20261026T080000Z",
        ),
        &paris(),
        day(2026, 9, 1),
        day(2027, 1, 1),
    );
    assert_eq!(r.last().unwrap(), "2026-10-26 09:00");
}

#[test]
fn unknown_tzid_is_floating_and_vtimezone_defines_custom_zones() {
    let tz = Tz::fixed(3600);
    let r = run(
        &vevent("DTSTART;TZID=Nowhere/Land:20260302T090000"),
        &tz,
        day(2026, 3, 2),
        day(2026, 3, 3),
    );
    assert_eq!(r, d(&["2026-03-02 09:00"]));
    let text = "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:Custom Zone\nBEGIN:STANDARD\nDTSTART:19700101T000000\nTZOFFSETFROM:+0500\nTZOFFSETTO:+0500\nEND:STANDARD\nEND:VTIMEZONE\nBEGIN:VEVENT\nUID:c\nDTSTART;TZID=Custom Zone:20260302T090000\nEND:VEVENT\nEND:VCALENDAR\n";
    let cal = Calendar::parse(text).unwrap();
    let evs: Vec<Event> = cal.events().cloned().collect();
    let before: Vec<String> = expand_all(&evs, day(2026, 3, 1), day(2026, 3, 4), &tz)
        .iter()
        .map(|o| fmt(o.start))
        .collect();
    assert_eq!(before, d(&["2026-03-02 09:00"])); // not registered yet: floating
    cal.register_timezones(&tz);
    let after: Vec<String> = expand_all(&evs, day(2026, 3, 1), day(2026, 3, 4), &tz)
        .iter()
        .map(|o| fmt(o.start))
        .collect();
    assert_eq!(after, d(&["2026-03-02 05:00"])); // 09:00 at +5 is 04:00Z, 05:00 at +1
}

#[test]
fn windows_zone_names_resolve() {
    let r = run(
        &vevent("DTSTART;TZID=W. Europe Standard Time:20260701T090000"),
        &Tz::fixed(0),
        day(2026, 7, 1),
        day(2026, 7, 2),
    );
    assert_eq!(r, d(&["2026-07-01 07:00"])); // Berlin summer time is +2
    let r = run(
        &vevent("DTSTART;TZID=\"Pacific Standard Time\":20260115T090000"),
        &Tz::fixed(0),
        day(2026, 1, 15),
        day(2026, 1, 16),
    );
    assert_eq!(r, d(&["2026-01-15 17:00"]));
    let r = run(
        &vevent("DTSTART;TZID=/mozilla.org/20050126_1/Europe/Berlin:20260115T090000"),
        &Tz::fixed(0),
        day(2026, 1, 15),
        day(2026, 1, 16),
    );
    assert_eq!(r, d(&["2026-01-15 08:00"]));
}

#[test]
fn occurrences_carry_their_calendar() {
    let mut ev = events(&vevent(
        "DTSTART:20260302T090000Z\nRRULE:FREQ=DAILY;COUNT=2",
    ));
    ev[0].cal = 7;
    let occ = expand_all(&ev, day(2026, 3, 1), day(2026, 3, 5), &Tz::fixed(0));
    assert_eq!(occ.len(), 2);
    assert!(occ.iter().all(|o| o.cal == 7));
    // `cal` is not serialized and parses as 0
    let text = Calendar {
        props: vec![],
        items: vec![rosie_calendar::event::Item::Event(Box::new(ev[0].clone()))],
    }
    .to_ics();
    assert_eq!(
        Calendar::parse(&text).unwrap().events().next().unwrap().cal,
        0
    );
}

// ------------------------------------------------------------------ bounds

#[test]
fn unbounded_daily_rule_queried_fifty_years_later() {
    let t = Instant::now();
    let r = dates(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY",
        day(2076, 1, 1),
        day(2076, 1, 8),
    );
    assert_eq!(
        r,
        d(&[
            "2076-01-01",
            "2076-01-02",
            "2076-01-03",
            "2076-01-04",
            "2076-01-05",
            "2076-01-06",
            "2076-01-07"
        ])
    );
    let r = run(
        &vevent("DTSTART;TZID=Europe/Paris:20260101T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO"),
        &ny(),
        day(2076, 7, 1),
        day(2076, 7, 8),
    );
    assert_eq!(r.len(), 1);
    assert!(r[0].ends_with("03:00"), "{r:?}"); // 07:00Z in summer... Paris is CEST: 09:00 -> 07:00Z -> 03:00 EDT
                                               // counted rule that has ended, and a huge COUNT: both fast and correct
    assert!(dates(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=10",
        day(2076, 1, 1),
        day(2076, 1, 8)
    )
    .is_empty());
    let r = dates(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=1000000",
        day(2076, 1, 1),
        day(2076, 1, 3),
    );
    assert_eq!(r, d(&["2076-01-01", "2076-01-02"]));
    assert!(t.elapsed().as_millis() < 2000, "{:?}", t.elapsed());
}

#[test]
fn instance_and_period_caps_hold() {
    // a hundred years of a daily rule is capped, not hung
    let t = Instant::now();
    let r = dates(
        "DTSTART:20260101T090000\nRRULE:FREQ=DAILY",
        day(2026, 1, 1),
        day(2126, 1, 1),
    );
    assert_eq!(r.len(), 5000);
    // a rule that never matches terminates (Feb 30 style: BYMONTHDAY=31 in February)
    let r = dates(
        "DTSTART:20260101T090000\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=31",
        day(2026, 1, 1),
        day(2126, 1, 1),
    );
    assert!(r.is_empty());
    assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
}
