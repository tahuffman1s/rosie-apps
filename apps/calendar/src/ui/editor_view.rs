//! Editor, delete confirmation and the read-only event detail.

use super::editor::{reminder_text, repeat_text, Editor, Focus};
use super::marks::mark_view;
use super::*;
use rosie_app::app_frame;
use rosie_app::rosie_ui::theme::*;

impl CalApp {
    pub(super) fn edit_view(&self, cx: &Ctx, ed: &Editor) -> El<Msg> {
        let field = |f: Focus, value: &str, ph: &str| {
            let on = ed.focus == f;
            let mut t = text_field(value, ph)
                .focused(on)
                .on_tap_at(move |i| Msg::Focus(f, i));
            if on {
                t = t.cursor(ed.cursor);
            }
            t
        };
        let title_f = field(Focus::Title, &ed.title, "Title");
        let loc_f = field(Focus::Location, &ed.location, "Location");
        let desc_f = field(Focus::Description, &ed.description, "Description");
        let head = if ed.base.is_some() {
            "Edit event"
        } else {
            "New event"
        };
        if let Some(p) = &self.probe {
            let mut p = p.borrow_mut();
            p.screen = "edit";
            p.has_save = true;
            p.has_delete = ed.base.is_some();
            p.read_only_label = false;
            p.editor_choices = ed.targets.iter().map(|c| self.remote.name_of(*c)).collect();
            p.editor_cal = self.remote.name_of(ed.cal);
            p.notice = self.notice.clone().unwrap_or_default();
        }
        if ed.focus != Focus::None {
            let label_txt = if ed.focus == Focus::Description {
                "Done"
            } else {
                "Next"
            };
            let col = column(vec![])
                .gap(S)
                .padding(Insets::new(S, MARGIN, 0, MARGIN))
                .fixed(FIELD_H, title_f.el())
                .fixed(FIELD_H, loc_f.el())
                .fixed(FIELD_H, desc_f.el());
            // The fields keep the page margin; the keyboard goes edge to edge, as in every app.
            let col = column(vec![]).push(col.el()).spacer();
            // A USB keyboard types into the field (`RosieApp::typed`): no on-screen keyboard.
            let col = if cx.has_keyboard() {
                col
            } else {
                col.push(
                    keyboard(ed.kb, Msg::Key)
                        .cursor_keys(true)
                        .enter_label(label_txt)
                        .el(),
                )
            };
            return app_frame(cx, head, Msg::CancelEdit, col.el());
        }
        let step = |name: &str, value: String, btns: Vec<(&str, Msg)>| -> El<Msg> {
            let mut r = row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .fixed(110, label(name, BODY).el())
                .flex(1, label(value, BODY).lines(1).el());
            for (t, m) in btns {
                r = r.item(Size::Auto, secondary(t, m).el());
            }
            r.el()
        };
        let mut rows = column(vec![])
            .gap(10)
            .padding(Insets::new(S, MARGIN, M, MARGIN))
            .fixed(FIELD_H, title_f.el())
            .fixed(FIELD_H, loc_f.el())
            .fixed(FIELD_H, desc_f.el());
        rows = rows.fixed(
            BUTTON_H,
            row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .fixed(110, label("All day", BODY).el())
                .spacer()
                .item(Size::Auto, toggle(ed.all_day, Msg::ToggleAllDay).el())
                .el(),
        );
        let d = ed.date;
        rows = rows.fixed(
            BUTTON_H,
            step(
                "Date",
                format!(
                    "{} {} {}",
                    d.weekday().short_name(),
                    d.day,
                    &MONTHS[d.month as usize - 1][..3]
                ),
                vec![("-1d", Msg::DayStep(-1)), ("+1d", Msg::DayStep(1))],
            ),
        );
        rows = rows.fixed(
            BUTTON_H,
            step(
                "Month",
                format!("{} {}", &MONTHS[d.month as usize - 1][..3], d.year),
                vec![("-1m", Msg::MonthStep(-1)), ("+1m", Msg::MonthStep(1))],
            ),
        );
        if !ed.all_day {
            rows = rows.fixed(
                BUTTON_H,
                step(
                    "Start",
                    ed.start_text(),
                    vec![
                        ("-1h", Msg::StartStep(-60)),
                        ("+1h", Msg::StartStep(60)),
                        ("-15m", Msg::StartStep(-15)),
                        ("+15m", Msg::StartStep(15)),
                    ],
                ),
            );
            rows = rows.fixed(
                BUTTON_H,
                step(
                    "Length",
                    ed.length_text(),
                    vec![
                        ("-30m", Msg::LengthStep(-30)),
                        ("+30m", Msg::LengthStep(30)),
                    ],
                ),
            );
        } else {
            rows = rows.fixed(
                BUTTON_H,
                step(
                    "Length",
                    ed.length_text(),
                    vec![("-1d", Msg::LengthStep(-1)), ("+1d", Msg::LengthStep(1))],
                ),
            );
        }
        let pick = |name: &str, value: String, m: Msg| -> El<Msg> {
            row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .fixed(110, label(name, BODY).el())
                .flex(1, secondary(value, m).el())
                .el()
        };
        rows = rows.fixed(
            BUTTON_H,
            pick("Repeat", repeat_text(ed.repeat).into(), Msg::CycleRepeat),
        );
        rows = rows.fixed(
            BUTTON_H,
            pick("Remind", reminder_text(ed.reminder()), Msg::CycleReminder),
        );
        if ed.targets.len() > 1 {
            rows = rows.fixed(
                BUTTON_H,
                row(vec![])
                    .gap(S)
                    .cross(Cross::Center)
                    .fixed(110, label("Calendar", BODY).el())
                    .fixed(44, mark_view(ed.cal).el())
                    .flex(
                        1,
                        secondary(self.remote.name_of(ed.cal), Msg::CycleCalendar).el(),
                    )
                    .el(),
            );
        }
        rows = rows.spacer();
        let mut btns = row(vec![]).gap(M).flex(1, primary("Save", Msg::Save).el());
        if ed.base.is_some() {
            btns = btns.flex(1, secondary("Delete", Msg::AskDelete).el());
        }
        btns = btns.flex(1, quiet("Cancel", Msg::CancelEdit).el());
        rows = rows.push(btns.el());
        let mut body = column(vec![]).flex(1, rows.el());
        if let Some(n) = &self.notice {
            body = body.push(label(n.clone(), CAPTION).lines(2).center().el());
        }
        app_frame(cx, head, Msg::CancelEdit, body.el())
    }

    pub(super) fn confirm_view(&self, cx: &Ctx, cal: u32, uid: &str) -> El<Msg> {
        let ev = self.find_event(cal, uid);
        let name = ev.as_ref().map(|e| e.summary.clone()).unwrap_or_default();
        let repeats = ev.as_ref().is_some_and(|e| e.rrule.is_some());
        if let Some(p) = &self.probe {
            p.borrow_mut().screen = "confirm";
        }
        let mut col = column(vec![])
            .gap(XL)
            .padding(Insets::xy(MARGIN, XXL))
            .push(label("Delete this event?", TITLE).center().el())
            .push(
                label(
                    if name.is_empty() {
                        "(untitled)".to_string()
                    } else {
                        name
                    },
                    BODY,
                )
                .lines(2)
                .center()
                .el(),
            );
        if cal != 0 {
            col = col.push(
                label(
                    format!(
                        "It will also be deleted from {} on the server.",
                        self.remote.name_of(cal)
                    ),
                    CAPTION,
                )
                .lines(2)
                .center()
                .el(),
            );
        }
        if repeats {
            col = col.push(
                label("It repeats: every occurrence is deleted.", CAPTION)
                    .center()
                    .el(),
            );
        }
        col = col
            .push(primary("Delete", Msg::ConfirmDelete).el())
            .push(secondary("Keep", Msg::CancelEdit).el())
            .spacer();
        app_frame(cx, "Delete event", Msg::CancelEdit, col.el())
    }

    /// Details of an event in a read-only calendar: no Save, no Delete.
    pub(super) fn detail_view(&self, cx: &Ctx, ev: &Event) -> El<Msg> {
        let ed = Editor::from_event(ev, &self.tz);
        if let Some(p) = &self.probe {
            let mut p = p.borrow_mut();
            p.screen = "detail";
            p.has_save = false;
            p.has_delete = false;
            p.read_only_label = true;
        }
        let d = ed.date;
        let when = if ed.all_day {
            ed.length_text()
        } else {
            let end = ed.start_min + ed.dur_min;
            if ed.dur_min == 0 {
                ed.start_text()
            } else {
                format!("{} - {}", ed.start_text(), super::clock(end as i64))
            }
        };
        let line = |k: &str, v: String| -> El<Msg> {
            row(vec![])
                .gap(S)
                .fixed(110, label(k, CAPTION).el())
                .flex(1, label(v, BODY).lines(3).el())
                .el()
        };
        let mut col = column(vec![])
            .gap(L)
            .padding(Insets::new(M, MARGIN, M, MARGIN))
            .push(
                label(
                    if ev.summary.is_empty() {
                        "(untitled)".into()
                    } else {
                        ev.summary.clone()
                    },
                    HEADLINE,
                )
                .lines(2)
                .el(),
            )
            .push(line(
                "Date",
                format!(
                    "{} {} {} {}",
                    d.weekday().short_name(),
                    d.day,
                    &MONTHS[d.month as usize - 1][..3],
                    d.year
                ),
            ))
            .push(line(
                "Time",
                if ed.all_day { "All day".into() } else { when },
            ));
        if ev.rrule.is_some() {
            col = col.push(line("Repeat", repeat_text(ed.repeat).into()));
        }
        if !ev.location.is_empty() {
            col = col.push(line("Location", ev.location.clone()));
        }
        if !ev.description.is_empty() {
            col = col.push(line("Notes", ev.description.clone()));
        }
        col = col.push(
            row(vec![])
                .gap(S)
                .cross(Cross::Center)
                .item(Size::Auto, mark_view(ev.cal).el())
                .flex(
                    1,
                    label(
                        format!("{} \u{b7} Read-only calendar", self.remote.name_of(ev.cal)),
                        BODY.color(INK_2),
                    )
                    .lines(2)
                    .el(),
                )
                .el(),
        );
        col = col.spacer().push(secondary("Back", Msg::CancelEdit).el());
        app_frame(cx, "Event", Msg::CancelEdit, col.el())
    }
}
