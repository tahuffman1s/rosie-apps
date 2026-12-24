//! Corpus of hand-written iCalendar files in the style of common producers: each
//! must parse, round-trip stably and survive an edit of SUMMARY without losing lines.

use rosie_calendar::ical::{parse_components_bytes, unfold_bytes, Component, Prop};
use rosie_calendar::{Calendar, Event};
use std::fs;
use std::path::PathBuf;

fn fixtures() -> Vec<(String, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ical");
    let mut v: Vec<(String, Vec<u8>)> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ics"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read(&p).unwrap(),
            )
        })
        .collect();
    v.sort();
    v
}

/// Unfolded content lines of written output, upper-cased names, as a sorted multiset,
/// without the properties an edit is allowed to change.
fn lines_except_edited(ics: &str) -> Vec<String> {
    const SKIP: [&str; 4] = ["SUMMARY", "DTSTAMP", "LAST-MODIFIED", "SEQUENCE"];
    let mut v: Vec<String> = unfold_bytes(ics.as_bytes())
        .into_iter()
        .filter(|l| {
            let name = l
                .split([':', ';'])
                .next()
                .unwrap_or("")
                .to_ascii_uppercase();
            !SKIP.contains(&name.as_str())
        })
        .collect();
    v.sort();
    v
}

fn flatten(c: &Component, out: &mut Vec<Prop>) {
    out.extend(c.props.iter().cloned());
    for ch in &c.children {
        flatten(ch, out);
    }
}

/// Properties the event model rewrites (so their exact text may legitimately change).
const MODELLED: [&str; 17] = [
    "UID",
    "DTSTAMP",
    "DTSTART",
    "DTEND",
    "DURATION",
    "SUMMARY",
    "DESCRIPTION",
    "LOCATION",
    "RRULE",
    "RDATE",
    "EXDATE",
    "RECURRENCE-ID",
    "TRIGGER",
    "ACTION",
    "DUE",
    "VERSION",
    "PRODID",
];

#[test]
fn corpus_is_present() {
    assert!(fixtures().len() >= 15);
}

#[test]
fn every_fixture_parses_and_round_trips_stably() {
    for (name, bytes) in fixtures() {
        let cal = Calendar::parse_bytes(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!cal.items.is_empty(), "{name}: nothing parsed");
        let w1 = cal.to_ics();
        let again = Calendar::parse_bytes(w1.as_bytes()).unwrap();
        assert_eq!(again, cal, "{name}: parse(write(parse(x))) differs");
        assert_eq!(again.to_ics(), w1, "{name}: second write differs");
        for l in w1.split("\r\n") {
            assert!(l.len() <= 75, "{name}: line over 75 octets: {l}");
        }
    }
}

#[test]
fn unknown_properties_parameters_and_components_survive() {
    for (name, bytes) in fixtures() {
        let cal = Calendar::parse_bytes(&bytes).unwrap();
        let written = cal.to_ics();
        let mut before = Vec::new();
        for top in parse_components_bytes(&bytes).unwrap() {
            flatten(&top, &mut before);
        }
        let mut after = Vec::new();
        for top in parse_components_bytes(written.as_bytes()).unwrap() {
            flatten(&top, &mut after);
        }
        for p in before
            .iter()
            .filter(|p| !MODELLED.contains(&p.name.as_str()))
        {
            let n = |v: &[Prop]| v.iter().filter(|q| *q == p).count();
            assert!(n(&after) >= n(&before), "{name}: lost {:?}", p);
        }
        // parameters on SUMMARY/LOCATION/DESCRIPTION and DTSTART-like properties
        for p in before
            .iter()
            .filter(|p| ["SUMMARY", "LOCATION", "DESCRIPTION"].contains(&p.name.as_str()))
        {
            for (k, v) in &p.params {
                assert!(
                    after
                        .iter()
                        .any(|q| q.name == p.name
                            && q.params.iter().any(|(k2, v2)| k2 == k && v2 == v)),
                    "{name}: lost param {k}={v}"
                );
            }
        }
    }
}

fn edit_summaries(cal: &mut Calendar) {
    for it in cal.items.iter_mut() {
        if let rosie_calendar::event::Item::Event(e) = it {
            let ev: &mut Event = e;
            ev.summary = format!("EDITED {}", ev.summary);
        }
    }
}

#[test]
fn editing_summary_keeps_every_other_line() {
    for (name, bytes) in fixtures() {
        let cal = Calendar::parse_bytes(&bytes).unwrap();
        let base = lines_except_edited(&cal.to_ics());
        let mut edited = cal.clone();
        edit_summaries(&mut edited);
        let out = edited.to_ics();
        assert!(
            out.contains("EDITED") || cal.events().next().is_none(),
            "{name}: edit not written"
        );
        assert_eq!(
            lines_except_edited(&out),
            base,
            "{name}: lines changed by a SUMMARY edit"
        );
        // and the result is again stable
        let re = Calendar::parse_bytes(out.as_bytes()).unwrap();
        assert_eq!(re, edited, "{name}");
        assert_eq!(re.to_ics(), out, "{name}");
    }
}

#[test]
fn vtodo_and_vjournal_are_preserved_verbatim_and_not_events() {
    let bytes =
        fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ical/vtodo.ics"))
            .unwrap();
    let cal = Calendar::parse_bytes(&bytes).unwrap();
    assert_eq!(cal.events().count(), 1);
    let out = cal.to_ics();
    for needle in [
        "BEGIN:VTODO",
        "DUE;VALUE=DATE:20261210",
        "SUMMARY:Buy example milk",
        "STATUS:NEEDS-ACTION",
        "END:VTODO",
        "BEGIN:VJOURNAL",
        "SUMMARY:Journal entry",
    ] {
        assert!(out.contains(needle), "{needle}");
    }
    // the VTODO's alarm is not an event alarm and is untouched
    assert!(out.contains("DESCRIPTION:Task reminder"));
    // nothing from the task is shown
    let tz = rosie_calendar::Tz::fixed(0);
    let evs: Vec<Event> = cal.events().cloned().collect();
    let occ = rosie_calendar::expand_all(
        &evs,
        rosie_calendar::Date::ymd(2026, 12, 1).midnight(),
        rosie_calendar::Date::ymd(2026, 12, 31).midnight(),
        &tz,
    );
    assert_eq!(occ.len(), 1);
    assert_eq!(occ[0].summary, "An event next to a task");
}

#[test]
fn text_escaping_and_params_decode() {
    let bytes = fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ical/attendees.ics"),
    )
    .unwrap();
    let cal = Calendar::parse_bytes(&bytes).unwrap();
    let e = cal.events().next().unwrap();
    assert_eq!(e.summary, "Review, with commas; and semicolons");
    assert_eq!(
        e.description,
        "Line one\nLine two\nLine three with backslash \\ done"
    );
    let top = &parse_components_bytes(&bytes).unwrap()[0];
    let ev = &top.children[0];
    let org = ev.prop("ORGANIZER").unwrap();
    assert_eq!(org.param("CN").as_deref(), Some("Doe, Jane: Example Corp."));
    let caret = ev
        .props
        .iter()
        .find(|p| p.value.contains("caret@"))
        .unwrap();
    assert_eq!(
        caret.param("CN").as_deref(),
        Some("Caret \"quoted\" name\nwith newline ^ caret")
    );
    // the list-valued parameter keeps both quoted values
    let deleg = ev
        .props
        .iter()
        .find(|p| p.param("DELEGATED-TO").is_some())
        .unwrap();
    assert!(deleg
        .params
        .iter()
        .any(|(k, v)| k == "DELEGATED-TO"
            && v == "\"mailto:a@example.org\",\"mailto:b@example.org\""));
    let out = cal.to_ics();
    assert!(out.contains("CN=\"Caret ^'quoted^' name^nwith newline ^^ caret\""));
    assert!(out.contains("X-EMPTY:\r\n"));
}

#[test]
fn bom_lf_lowercase_and_continuations() {
    let bytes = fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ical/lf_lowercase_bom.ics"),
    )
    .unwrap();
    assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
    let cal = Calendar::parse_bytes(&bytes).unwrap();
    let e = cal.events().next().unwrap();
    assert_eq!(e.summary, "Lowercasefolded with space");
    assert_eq!(e.description, "Tab continuation:second part");
    assert_eq!(e.tzid(), Some("Europe/London"));
    let out = cal.to_ics();
    assert!(out.contains("X-LOWER;X-PARAM=1:kept"));
    assert!(out.starts_with("BEGIN:VCALENDAR\r\n"));
}

#[test]
fn utf8_split_across_folded_lines_is_repaired() {
    // A producer that folds in the middle of a multi-byte character.
    let mut bytes = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:split@example.org\r\nDTSTART:20261201T100000Z\r\nSUMMARY:caf".to_vec();
    let e_acute = "\u{e9}".as_bytes();
    bytes.push(e_acute[0]);
    bytes.extend_from_slice(b"\r\n ");
    bytes.push(e_acute[1]);
    bytes.extend_from_slice(b"!\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    let cal = Calendar::parse_bytes(&bytes).unwrap();
    assert_eq!(cal.events().next().unwrap().summary, "caf\u{e9}!");
}

#[test]
fn long_base64_attach_folds_and_unfolds() {
    let bytes = fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ical/folded_utf8.ics"),
    )
    .unwrap();
    let cal = Calendar::parse_bytes(&bytes).unwrap();
    let out = cal.to_ics();
    let attach: Vec<String> = unfold_bytes(out.as_bytes())
        .into_iter()
        .filter(|l| l.starts_with("ATTACH;"))
        .collect();
    assert_eq!(attach.len(), 1);
    assert!(attach[0].len() > 1000);
    assert!(cal
        .events()
        .next()
        .unwrap()
        .summary
        .contains("M\u{fc}nchen"));
}

#[test]
fn nested_unknown_components_survive() {
    let bytes = fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ical/nested_unknown.ics"),
    )
    .unwrap();
    let cal = Calendar::parse_bytes(&bytes).unwrap();
    let out = cal.to_ics();
    for needle in [
        "BEGIN:X-EXAMPLE-COMPONENT",
        "BEGIN:X-DEEPER",
        "X-DEEPEST;P=Q:2",
        "BEGIN:X-IN-ALARM",
        "no trigger at all",
        "X-CALENDAR-LEVEL;X-P=1:kept",
    ] {
        assert!(out.contains(needle), "{needle}");
    }
}
