//! Test hook: a shared record of what the UI last showed, plus a queue of messages to
//! deliver from `tick`. Off unless `CalApp::probe()` was called (tests and renders only).

use super::Msg;
use crate::civil::Date;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Default)]
pub struct ProbeData {
    /// "browse", "edit", "detail", "confirm", "accounts", "add-account", "remove-account".
    pub screen: &'static str,
    pub notice: String,
    /// Events in the merged list and reminder banners showing (browse).
    pub event_count: usize,
    pub banner: usize,
    pub status: String,
    /// Event count per in-month day of the month grid (browse, Month mode).
    pub month: Vec<(Date, usize)>,
    /// "Title [Calendar]" per agenda item in order (browse, Agenda mode).
    pub agenda: Vec<String>,
    /// Titles of the day view rows.
    pub day: Vec<String>,
    pub editor_choices: Vec<String>,
    pub editor_cal: String,
    pub has_save: bool,
    pub has_delete: bool,
    pub read_only_label: bool,
    pub form_status: String,
    pub accounts_calendars: Vec<(String, bool)>,
    /// Messages to deliver, one per tick (the tick runs at 1 s while this is not empty).
    pub inject: VecDeque<Msg>,
    /// A tick waited longer than the settle limit for a worker (the test must fail).
    pub timed_out: bool,
}

pub type Probe = Rc<RefCell<ProbeData>>;

pub fn push(p: &Probe, msgs: impl IntoIterator<Item = Msg>) {
    p.borrow_mut().inject.extend(msgs);
}
