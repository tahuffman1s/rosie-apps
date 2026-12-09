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

/// Writes `icon.png` (128x128 grayscale line art) with a minimal PNG encoder.
#[cfg(test)]
mod icon {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    fn render() -> Vec<u8> {
        const N: usize = 128;
        let mut px = vec![255u8; N * N];
        let mut rect = |x0: usize, y0: usize, x1: usize, y1: usize| {
            for y in y0..y1 {
                for x in x0..x1 {
                    px[y * N + x] = 0;
                }
            }
        };
        // frame (4px), header bar, binder rings, 5x3 day squares
        rect(16, 24, 112, 28);
        rect(16, 108, 112, 112);
        rect(16, 24, 20, 112);
        rect(108, 24, 112, 112);
        rect(16, 24, 112, 48);
        rect(36, 12, 44, 36);
        rect(84, 12, 92, 36);
        for r in 0..3 {
            for c in 0..5 {
                let (x, y) = (28 + c * 16, 58 + r * 16);
                rect(x, y, x + 8, y + 8);
            }
        }
        let mut raw = Vec::new();
        for y in 0..N {
            raw.push(0);
            raw.extend(&px[y * N..(y + 1) * N]);
        }
        // zlib with stored blocks
        let mut z = vec![0x78, 0x01];
        let mut chunks = raw.chunks(65535).peekable();
        while let Some(c) = chunks.next() {
            z.push(if chunks.peek().is_none() { 1 } else { 0 });
            z.extend((c.len() as u16).to_le_bytes());
            z.extend((!(c.len() as u16)).to_le_bytes());
            z.extend(c);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &x in &raw {
            a = (a + x as u32) % 65521;
            b = (b + a) % 65521;
        }
        z.extend(((b << 16) | a).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend((N as u32).to_be_bytes());
        ihdr.extend((N as u32).to_be_bytes());
        ihdr.extend([8, 0, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    #[ignore = "regenerates icon.png"]
    fn write_icon() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/icon.png");
        std::fs::write(p, render()).unwrap();
    }
}
