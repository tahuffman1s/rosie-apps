//! Sync engine tests against the fake server.
mod support;
use rosie_calendar::caldav::cache::Op;
use rosie_calendar::caldav::http::NetError;
use rosie_calendar::event::Calendar;
use std::sync::Arc;
use support::*;

const IN1: &str = "20261215T100000Z";
const IN2: &str = "20270110T100000Z";
const IN3: &str = "20270601T100000Z";
const OLD: &str = "20200101T100000Z";
const FAR: &str = "20290101T100000Z";

fn href(uid: &str) -> String {
    format!("{CAL}{uid}.ics")
}

fn local_create(e: &Env, uid: &str, summary: &str) {
    let cal = Calendar::parse(&ics(uid, summary, IN1)).unwrap();
    let mut c = e.cache.lock().unwrap();
    c.local_create(&href(uid), cal);
    c.save_all().unwrap();
}

fn local_edit(e: &Env, uid: &str, summary: &str) {
    let mut c = e.cache.lock().unwrap();
    let h = c.href_for_uid(uid).unwrap();
    let mut cal = c.get(&h).unwrap().cal.clone().unwrap();
    for it in cal.items.iter_mut() {
        if let rosie_calendar::event::Item::Event(ev) = it {
            ev.summary = summary.to_string();
        }
    }
    assert!(c.local_update(&h, cal));
    c.save_all().unwrap();
}

fn local_delete(e: &Env, uid: &str) {
    let mut c = e.cache.lock().unwrap();
    let h = c.href_for_uid(uid).unwrap();
    c.local_delete(&h);
    c.save_all().unwrap();
}

fn outbox_len(e: &Env) -> usize {
    e.cache.lock().unwrap().outbox.len()
}

fn seed3(e: &Env) {
    e.fake.put_event("u1", "One", IN1);
    e.fake.put_event("u2", "Two", IN2);
    e.fake.put_event("u3", "Three", IN3);
}

#[test]
fn initial_sync_is_windowed() {
    let e = Env::new();
    seed3(&e);
    e.fake.put_event("old", "Old", OLD);
    e.fake.put_event("far", "Far", FAR);
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!((r.added, r.changed, r.removed), (3, 0, 0));
    assert_eq!(e.summaries(), vec!["One", "Three", "Two"]);
    // state PROPFIND, windowed query, one multiget
    let log = e.fake.log();
    assert_eq!(
        log.len(),
        3,
        "{:?}",
        log.iter()
            .map(|l| (&l.method, &l.report))
            .collect::<Vec<_>>()
    );
    assert_eq!(log[0].method, "PROPFIND");
    assert_eq!(e.fake.count_report("calendar-query"), 1);
    let q = log
        .iter()
        .find(|l| l.report.as_deref() == Some("calendar-query"))
        .unwrap();
    assert!(q.body.contains("start=\"20261110T120000Z\""), "{}", q.body);
    assert!(q.body.contains("end=\"20271205T120000Z\""));
    assert_eq!(e.fake.count_report("calendar-multiget"), 1);
    let c = e.cache.lock().unwrap();
    assert!(c.meta.sync_token.is_some() && c.meta.ctag.is_some() && c.meta.window.is_some());
}

#[test]
fn unchanged_second_sync_is_one_request() {
    let e = Env::new();
    seed3(&e);
    e.sync();
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!(r.error, None);
    assert!(!r.touched());
    let log = e.fake.log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].report.as_deref(), Some("sync-collection"));
}

#[test]
fn incremental_sync_via_token() {
    let e = Env::new();
    seed3(&e);
    e.sync();
    e.fake.put_event("u4", "Four", IN1);
    e.fake.edit_event("u1", "One edited");
    e.fake.remove_event("u2");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!((r.added, r.changed, r.removed), (1, 1, 1));
    assert_eq!(e.summaries(), vec!["Four", "One edited", "Three"]);
    let log = e.fake.log();
    assert_eq!(log.len(), 2);
    assert_eq!(e.fake.count_report("sync-collection"), 1);
    assert_eq!(e.fake.count_report("calendar-multiget"), 1);
    let mg = log
        .iter()
        .find(|l| l.report.as_deref() == Some("calendar-multiget"))
        .unwrap();
    assert!(!mg.body.contains("u3.ics"), "unchanged resource refetched");
    // and quiet again afterwards
    e.fake.clear_log();
    e.sync();
    assert_eq!(e.fake.log().len(), 1);
}

#[test]
fn invalid_token_triggers_full_resync() {
    let e = Env::new();
    seed3(&e);
    e.sync();
    e.fake.invalidate_tokens();
    e.fake.put_event("u4", "Four", IN1);
    e.fake.remove_event("u3");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!((r.added, r.removed), (1, 1));
    assert_eq!(e.summaries(), vec!["Four", "One", "Two"]);
    assert!(e.fake.count_report("calendar-query") == 1);
    e.fake.clear_log();
    e.sync();
    assert_eq!(e.fake.log().len(), 1, "new token must work again");
}

#[test]
fn ctag_mode_without_sync_collection() {
    let e = Env::new();
    e.fake.set_sync_enabled(false);
    seed3(&e);
    let r = e.sync();
    assert_eq!(r.added, 3);
    assert!(e.cache.lock().unwrap().meta.sync_token.is_none());
    e.fake.clear_log();
    let r = e.sync();
    assert!(!r.touched());
    let log = e.fake.log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].method, "PROPFIND");
    // changes: edit, add, remove -> query + multiget of only the new/changed ones
    e.fake.edit_event("u1", "One edited");
    e.fake.put_event("u4", "Four", IN1);
    e.fake.remove_event("u2");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!((r.added, r.changed, r.removed), (1, 1, 1));
    assert_eq!(e.summaries(), vec!["Four", "One edited", "Three"]);
    assert_eq!(e.fake.count("PROPFIND"), 1);
    assert_eq!(e.fake.count_report("calendar-query"), 1);
    let log = e.fake.log();
    let mg = log
        .iter()
        .find(|l| l.report.as_deref() == Some("calendar-multiget"))
        .unwrap();
    assert!(
        mg.body.contains("u1.ics") && mg.body.contains("u4.ics") && !mg.body.contains("u3.ics")
    );
}

#[test]
fn server_without_sync_collection_support_falls_back_to_ctag() {
    let e = Env::new();
    seed3(&e);
    e.sync();
    assert!(e.cache.lock().unwrap().meta.sync_token.is_some());
    e.fake.set_sync_enabled(false);
    e.fake.put_event("u4", "Four", IN1);
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!(r.added, 1);
    assert!(e.cache.lock().unwrap().meta.no_sync_collection);
    e.fake.clear_log();
    e.sync();
    assert_eq!(e.fake.log().len(), 1);
}

#[test]
fn moved_window_triggers_full_resync() {
    let mut e = Env::new();
    seed3(&e);
    e.fake.put_event("nov", "November", "20261120T100000Z");
    e.sync();
    assert_eq!(e.summaries().len(), 4);
    // 3 days later: still the same window
    e.now += 3 * 86400;
    e.fake.clear_log();
    e.sync();
    assert_eq!(e.fake.log().len(), 1);
    // 25 days later the november event is outside the window and is dropped
    e.now += 22 * 86400;
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!(r.removed, 1);
    assert_eq!(e.summaries(), vec!["One", "Three", "Two"]);
    assert_eq!(e.fake.count_report("calendar-query"), 1);
}

#[test]
fn push_uses_conditional_headers() {
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.sync();
    local_create(&e, "new1", "Created");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!((r.pushed, r.conflicts), (1, 0));
    let put = e
        .fake
        .log()
        .into_iter()
        .find(|l| l.method == "PUT")
        .unwrap();
    assert_eq!(put.path, href("new1"));
    assert_eq!(
        put.headers.get("if-none-match").map(String::as_str),
        Some("*")
    );
    assert!(put.headers.get("if-match").is_none());
    assert!(put
        .headers
        .get("content-type")
        .unwrap()
        .starts_with("text/calendar"));
    assert!(put.body.contains("SUMMARY:Created"));
    let etag = e.fake.etag_of(&href("new1")).unwrap();
    assert_eq!(
        e.cache
            .lock()
            .unwrap()
            .get(&href("new1"))
            .unwrap()
            .etag
            .as_deref(),
        Some(etag.as_str())
    );
    assert!(!e.cache.lock().unwrap().get(&href("new1")).unwrap().dirty);
    assert_eq!(outbox_len(&e), 0);

    local_edit(&e, "new1", "Edited");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!(r.pushed, 1);
    let put = e
        .fake
        .log()
        .into_iter()
        .find(|l| l.method == "PUT")
        .unwrap();
    assert_eq!(put.headers.get("if-match"), Some(&etag));
    assert!(put.headers.get("if-none-match").is_none());
    assert_eq!(e.fake.summary_of("new1").as_deref(), Some("Edited"));

    let etag2 = e.fake.etag_of(&href("new1")).unwrap();
    local_delete(&e, "new1");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!(r.pushed, 1);
    let del = e
        .fake
        .log()
        .into_iter()
        .find(|l| l.method == "DELETE")
        .unwrap();
    assert_eq!(del.headers.get("if-match"), Some(&etag2));
    assert!(!e.fake.has("new1"));
    assert!(e.cache.lock().unwrap().get(&href("new1")).is_none());
    assert_eq!(outbox_len(&e), 0);
    assert_eq!(e.notes().len(), 0);
}

#[test]
fn create_then_edit_offline_is_one_put() {
    let e = Env::new();
    e.sync();
    local_create(&e, "n", "A");
    local_edit(&e, "n", "B");
    assert_eq!(outbox_len(&e), 1);
    e.fake.clear_log();
    e.sync();
    assert_eq!(e.fake.count("PUT"), 1);
    assert_eq!(e.fake.summary_of("n").as_deref(), Some("B"));
    // create + delete never reaches the server
    local_create(&e, "m", "X");
    local_delete(&e, "m");
    assert_eq!(outbox_len(&e), 0);
}

#[test]
fn conflict_412_keeps_server_version_and_writes_a_note() {
    let e = Env::new();
    e.fake.put_event("u1", "Original", IN1);
    e.sync();
    local_edit(&e, "u1", "Mine");
    e.fake.edit_event("u1", "Theirs");
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!(r.conflicts, 1);
    assert_eq!(r.pushed, 0);
    assert_eq!(r.notes.len(), 1);
    assert_eq!(
        e.fake.summary_of("u1").as_deref(),
        Some("Theirs"),
        "server untouched"
    );
    assert_eq!(
        e.summaries(),
        vec!["Theirs"],
        "cache has the server version"
    );
    assert_eq!(outbox_len(&e), 0);
    assert_eq!(e.notes(), vec!["Conflict copy: Mine"]);
    let ev = &e.note_events()[0];
    assert_ne!(ev.uid, "u1", "note has a fresh UID");
    assert!(
        ev.description.contains("Personal") && ev.description.contains("changed on the server"),
        "{}",
        ev.description
    );
    // the next sync is quiet
    e.fake.clear_log();
    e.sync();
    assert_eq!(e.fake.count("PUT"), 0);
    assert_eq!(e.notes().len(), 1);
}

#[test]
fn edit_of_server_deleted_event_becomes_a_note() {
    for as_404 in [false, true] {
        let e = Env::new();
        e.fake.set_put_missing_is_404(as_404);
        e.fake.put_event("u1", "Original", IN1);
        e.sync();
        local_edit(&e, "u1", "Mine");
        e.fake.remove_event("u1");
        let r = e.sync();
        assert_eq!(r.error, None, "as_404={as_404}");
        assert_eq!(r.conflicts, 1);
        assert_eq!(e.notes(), vec!["Conflict copy: Mine"]);
        assert!(
            e.summaries().is_empty(),
            "deleted on the server, so gone from the cache"
        );
        assert_eq!(outbox_len(&e), 0);
        assert!(!e.fake.has("u1"));
        assert!(e.note_events()[0]
            .description
            .contains("deleted on the server"));
    }
}

#[test]
fn retried_create_with_identical_server_copy_is_not_a_conflict() {
    let e = Env::new();
    e.sync();
    local_create(&e, "dup", "Same");
    // as if an earlier attempt arrived but its answer was lost; the server rewrote DTSTAMP
    let text = ics("dup", "Same", IN1).replace(
        "DTSTAMP:20261201T000000Z",
        "DTSTAMP:20261209T101010Z\r\nSEQUENCE:3",
    );
    e.fake.put_raw(&href("dup"), &text);
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!(r.conflicts, 0);
    assert!(e.notes().is_empty());
    assert_eq!(outbox_len(&e), 0);
    let c = e.cache.lock().unwrap();
    let en = c.get(&href("dup")).unwrap();
    assert!(!en.dirty);
    assert_eq!(en.etag, e.fake.etag_of(&href("dup")));
}

#[test]
fn create_that_collides_with_a_different_copy_is_a_conflict() {
    let e = Env::new();
    e.sync();
    local_create(&e, "dup", "Mine");
    e.fake.put_raw(&href("dup"), &ics("dup", "Different", IN1));
    let r = e.sync();
    assert_eq!(r.conflicts, 1);
    assert_eq!(e.notes(), vec!["Conflict copy: Mine"]);
    assert_eq!(e.summaries(), vec!["Different"]);
}

#[test]
fn delete_that_hits_404_is_done() {
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.sync();
    e.fake.remove_event("u1");
    local_delete(&e, "u1");
    let r = e.sync();
    assert_eq!((r.error, r.conflicts, r.pushed), (None, 0, 1));
    assert_eq!(outbox_len(&e), 0);
    assert!(e.summaries().is_empty());
}

#[test]
fn delete_that_hits_412_restores_the_server_copy() {
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.sync();
    local_delete(&e, "u1");
    e.fake.edit_event("u1", "One changed elsewhere");
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!(r.conflicts, 1);
    assert!(r.notes[0].contains("undone"), "{:?}", r.notes);
    assert!(e.fake.has("u1"));
    assert_eq!(e.summaries(), vec!["One changed elsewhere"]);
    assert_eq!(outbox_len(&e), 0);
    assert!(e.notes().is_empty(), "no note for a lost delete");
}

#[test]
fn offline_edits_are_queued_and_replayed_later() {
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.sync();
    local_create(&e, "n1", "New one");
    local_edit(&e, "u1", "One edited");
    local_create(&e, "n2", "New two");
    let off = rosie_calendar::caldav::session::Session::new(
        Arc::new(FailingTransport(NetError::Connect)),
        USER,
        rosie_calendar::caldav::http::Secret::new(PASS),
        true,
    );
    let r = e.sync_with(&off);
    assert_eq!(r.error, Some(NetError::Connect));
    assert_eq!(r.pushed, 0);
    assert_eq!(outbox_len(&e), 3);
    assert_eq!(e.fake.count("PUT"), 0);
    // order is kept: create n1, update u1, create n2
    let ops = e.cache.lock().unwrap().outbox.ops.clone();
    assert!(matches!(&ops[0], Op::Create { href: h } if h == &href("n1")));
    assert!(matches!(&ops[1], Op::Update { href: h, .. } if h == &href("u1")));
    assert!(matches!(&ops[2], Op::Create { href: h } if h == &href("n2")));
    let r = e.sync();
    assert_eq!((r.error, r.pushed), (None, 3));
    assert!(e.fake.has("n1") && e.fake.has("n2"));
    assert_eq!(e.fake.summary_of("u1").as_deref(), Some("One edited"));
    assert_eq!(outbox_len(&e), 0);
}

#[test]
fn server_error_during_push_keeps_the_outbox() {
    let e = Env::new();
    e.sync();
    local_create(&e, "n1", "New");
    for _ in 0..4 {
        e.fake.fail_next("PUT", Failure::Status(503, None));
    }
    let r = e.sync();
    assert_eq!(r.error, Some(NetError::Http(503)));
    assert_eq!(
        *e.sleeps.lock().unwrap(),
        vec![1, 2, 4]
            .into_iter()
            .map(std::time::Duration::from_secs)
            .collect::<Vec<_>>()
    );
    assert_eq!(outbox_len(&e), 1);
    assert!(e.cache.lock().unwrap().get(&href("n1")).unwrap().dirty);
    let r = e.sync();
    assert_eq!((r.error, r.pushed), (None, 1));
}

#[test]
fn rejected_create_is_saved_as_a_note_not_lost() {
    let e = Env::new();
    e.sync();
    // a resource outside the writable collection: the server answers 403
    let other = format!("{WORK}x.ics");
    {
        let mut c = e.cache.lock().unwrap();
        c.local_create(&other, Calendar::parse(&ics("x", "Rejected", IN1)).unwrap());
    }
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!(r.conflicts, 1);
    assert_eq!(e.notes(), vec!["Conflict copy: Rejected"]);
    assert!(e.note_events()[0]
        .description
        .contains("read-only on the server"));
    assert_eq!(outbox_len(&e), 0);
    assert!(e.summaries().is_empty());
}

#[test]
fn missing_etag_header_is_fetched_in_the_pull() {
    let e = Env::new();
    e.fake.set_put_no_etag(true);
    e.sync();
    local_create(&e, "n1", "New");
    let r = e.sync();
    assert_eq!((r.error, r.pushed), (None, 1));
    let c = e.cache.lock().unwrap();
    assert_eq!(
        c.get(&href("n1")).unwrap().etag,
        e.fake.etag_of(&href("n1"))
    );
    assert!(!c.get(&href("n1")).unwrap().dirty);
}

#[test]
fn multiget_batches_halve_on_413() {
    let e = Env::new();
    for i in 0..7 {
        e.fake
            .put_event(&format!("b{i}"), &format!("Event {i}"), IN1);
    }
    e.fake.set_multiget_max(Some(3));
    let r = e.sync();
    assert_eq!(r.error, None);
    assert_eq!(r.added, 7);
    // 50, 25, 12, 6 rejected; then 3 + 3 + 1
    assert_eq!(e.fake.count_report("calendar-multiget"), 7);
    // the same limit with a lower floor works for a single resource
    e.fake.set_multiget_max(Some(1));
    for i in 7..10 {
        e.fake
            .put_event(&format!("b{i}"), &format!("Event {i}"), IN1);
    }
    let r = e.sync();
    assert_eq!((r.error, r.added), (None, 3));
}

#[test]
fn edits_during_a_push_are_not_lost() {
    // The PUT of "Second" is in flight (done by hand here) when the user edits again.
    let e = Env::new();
    e.sync();
    local_create(&e, "n1", "First");
    e.sync();
    local_edit(&e, "n1", "Second");
    let (rev, etag, text) = {
        let c = e.cache.lock().unwrap();
        let en = c.get(&href("n1")).unwrap();
        (en.rev, en.etag.clone().unwrap(), en.text())
    };
    let resp = e
        .session
        .send(
            "PUT",
            &e.fake.url(&href("n1")),
            &[("If-Match", etag.as_str())],
            text.into_bytes(),
        )
        .unwrap();
    assert_eq!(resp.status, 204);
    local_edit(&e, "n1", "Third"); // user edit while the request was running
    e.cache
        .lock()
        .unwrap()
        .mark_pushed(&href("n1"), rev, resp.etag());
    assert!(
        e.cache.lock().unwrap().get(&href("n1")).unwrap().dirty,
        "newer edit must stay pending"
    );
    let r = e.sync();
    assert_eq!((r.error, r.pushed, r.conflicts), (None, 1, 0));
    assert_eq!(e.fake.summary_of("n1").as_deref(), Some("Third"));
}

fn forget_etag(e: &Env, uid: &str) {
    let mut c = e.cache.lock().unwrap();
    let h = c.href_for_uid(uid).unwrap();
    c.set_etag(&h, None);
}

#[test]
fn put_without_etag_header_fetches_it_immediately() {
    let e = Env::new();
    e.fake.set_put_no_etag(true);
    e.sync();
    local_create(&e, "n1", "New");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!((r.error, r.pushed), (None, 1));
    let log = e.fake.log();
    let put = log.iter().position(|l| l.method == "PUT").unwrap();
    assert_eq!(log[put + 1].method, "PROPFIND");
    assert_eq!(log[put + 1].path, href("n1"));
    assert_eq!(log[put + 1].depth.as_deref(), Some("0"));
    assert_eq!(
        e.cache.lock().unwrap().get(&href("n1")).unwrap().etag,
        e.fake.etag_of(&href("n1"))
    );
}

#[test]
fn update_with_unknown_etag_is_never_unconditional() {
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.sync();
    forget_etag(&e, "u1");
    local_edit(&e, "u1", "Edited");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!((r.error, r.pushed, r.conflicts), (None, 1, 0));
    let log = e.fake.log();
    let put = log.iter().position(|l| l.method == "PUT").unwrap();
    assert_eq!(log[put - 1].method, "PROPFIND", "etag fetched first");
    assert!(log[put].headers.contains_key("if-match"));
    assert_eq!(e.fake.summary_of("u1").as_deref(), Some("Edited"));
}

#[test]
fn update_with_unknown_etag_of_a_vanished_resource_is_a_conflict() {
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.sync();
    forget_etag(&e, "u1");
    local_edit(&e, "u1", "Mine");
    e.fake.remove_event("u1");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!((r.error, r.conflicts), (None, 1));
    assert_eq!(e.fake.count("PUT"), 0);
    assert_eq!(e.notes(), vec!["Conflict copy: Mine"]);
    assert_eq!(outbox_len(&e), 0);
}

#[test]
fn delete_with_unknown_etag_is_conditional_or_done() {
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.fake.put_event("u2", "Two", IN2);
    e.sync();
    for u in ["u1", "u2"] {
        forget_etag(&e, u);
        local_delete(&e, u);
    }
    e.fake.remove_event("u2");
    e.fake.clear_log();
    let r = e.sync();
    assert_eq!((r.error, r.pushed, r.conflicts), (None, 2, 0));
    let del = e
        .fake
        .log()
        .into_iter()
        .find(|l| l.method == "DELETE")
        .unwrap();
    assert!(del.headers.contains_key("if-match"));
    assert_eq!(
        e.fake.count("DELETE"),
        1,
        "the vanished one needs no DELETE"
    );
    assert!(!e.fake.has("u1"));
}

#[test]
fn auth_failure_during_push_keeps_the_pending_edit() {
    for code in [401u16, 407] {
        let e = Env::new();
        e.fake.put_event("u1", "One", IN1);
        e.sync();
        local_edit(&e, "u1", "Mine");
        local_create(&e, "n1", "New");
        e.fake.fail_next("PUT", Failure::Status(code, None));
        let r = e.sync();
        assert_eq!(r.error, Some(NetError::Auth), "{code}");
        assert_eq!(outbox_len(&e), 2);
        assert!(e.notes().is_empty(), "no conflict note for an auth failure");
        assert!(e.cache.lock().unwrap().get(&href("u1")).unwrap().dirty);
        // fixed credentials: the edits go through
        let r = e.sync();
        assert_eq!((r.error, r.pushed), (None, 2));
        assert_eq!(e.fake.summary_of("u1").as_deref(), Some("Mine"));
    }
    // 401 on DELETE as well
    let e = Env::new();
    e.fake.put_event("u1", "One", IN1);
    e.sync();
    local_delete(&e, "u1");
    e.fake.fail_next("DELETE", Failure::Status(401, None));
    assert_eq!(e.sync().error, Some(NetError::Auth));
    assert_eq!(outbox_len(&e), 1);
}
