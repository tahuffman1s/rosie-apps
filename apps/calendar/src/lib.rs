//! calendar: core logic (no UI, no I/O outside `store`).
//!
//! - `civil`: dates and naive date-times (hand-rolled, no dependencies)
//! - `ical`: RFC 5545 content lines, folding, escaping, durations
//! - `event`: `Event`/`Alarm`/`Calendar` model and iCalendar conversion
//! - `rrule`, `expand`: recurrence rules and occurrence expansion
//! - `views`: month / week / day view models
//! - `alarms`: due reminders
//! - `store`: directory of `<uid>.ics` files with CRUD
//! - `caldav`: sync trait stub

pub mod alarms;
pub mod caldav;
pub mod civil;
pub mod error;
pub mod event;
pub mod expand;
pub mod ical;
pub mod rrule;
pub mod store;
pub mod ui;
pub mod views;

pub use alarms::{due_alarms, DueAlarm, ReminderState};
pub use civil::{Date, Ndt, Weekday};
pub use error::{Error, Result};
pub use event::{Alarm, Calendar, Event, Trigger, When};
pub use expand::{expand_all, Occurrence};
pub use rrule::{Freq, Rrule};
pub use store::Store;
pub use views::{day_view, month_view, week_view, DayCell, DayView, MonthView, ViewConfig, WeekView};
