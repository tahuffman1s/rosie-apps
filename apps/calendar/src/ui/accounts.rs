//! Accounts screen (accounts, their calendars, sync window), the remove confirmation and
//! the messages that change them.

use super::agenda::paginate;
use super::marks::mark_view;
use super::settings::{BACK_MAX, FWD_MAX, FWD_MIN};
use super::*;
use crate::caldav::CalendarInfo;
use rosie_app::app_frame;
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::theme::*;

const ACC_BUDGET: u32 = 700;

enum ARow {
    Head(usize),
    Err(String),
    Cal(usize),
    Actions(usize),
    WindowBack,
    WindowFwd,
}

impl ARow {
    fn height(&self) -> u32 {
        match self {
            ARow::Head(_) => 96,
            ARow::Err(_) => 60,
            ARow::Cal(_) => 96,
            ARow::Actions(_) => 76,
            ARow::WindowBack | ARow::WindowFwd => 72,
        }
    }
}

impl CalApp {
    fn account_rows(&self) -> Vec<ARow> {
        let mut rows = vec![];
        for (ai, a) in self.remote.accounts.iter().enumerate() {
            rows.push(ARow::Head(ai));
            let cals: Vec<(usize, &CalendarInfo)> = self
                .remote
                .infos
                .iter()
                .enumerate()
                .filter(|(_, i)| i.account == a.id)
                .collect();
            if let Some(e) = cals.iter().find_map(|(_, i)| i.last_error.clone()) {
                rows.push(ARow::Err(e));
            }
            rows.extend(cals.iter().map(|(k, _)| ARow::Cal(*k)));
            rows.push(ARow::Actions(ai));
        }
        rows.push(ARow::WindowBack);
        rows.push(ARow::WindowFwd);
        rows
    }

    fn account_summary(&self, id: &str) -> String {
        let cals: Vec<&CalendarInfo> = self
            .remote
            .infos
            .iter()
            .filter(|i| i.account == id)
            .collect();
        let last = cals.iter().map(|c| c.last_sync).max().unwrap_or(0);
        let pending: usize = cals.iter().map(|c| c.pending).sum();
        let mut s = if last == 0 {
            "Not synced yet".to_string()
        } else {
            format!("Synced {}", remote::hhmm(last, &self.tz))
        };
        if pending > 0 {
            s.push_str(&format!(
                " \u{b7} {pending} change{} waiting",
                if pending == 1 { "" } else { "s" }
            ));
        }
        s
    }

    pub(super) fn accounts_view(&mut self, cx: &Ctx) -> El<Msg> {
        let rows = self.account_rows();
        let heights: Vec<u32> = rows.iter().map(ARow::height).collect();
        let pages = paginate(&heights, ACC_BUDGET, &|i| {
            matches!(rows[i], ARow::Head(_) | ARow::Err(_))
        });
        self.acc_page = self.acc_page.min(pages.len() - 1);
        let range = pages[self.acc_page].clone();
        if let Some(p) = &self.probe {
            let mut p = p.borrow_mut();
            p.screen = "accounts";
            p.accounts_calendars = self
                .remote
                .infos
                .iter()
                .map(|i| (i.name.clone(), i.visible))
                .collect();
            p.notice = self.notice.clone().unwrap_or_default();
        }
        let syncing = self.syncing();
        let mut col = column(vec![]);
        if !self.remote.has_accounts() {
            col = col.push(
                label(
                    "No accounts yet. Add a CalDAV account to see its calendars here.",
                    BODY.color(INK_2),
                )
                .lines(3)
                .center()
                .el(),
            );
        }
        for (k, r) in rows[range.clone()].iter().enumerate() {
            let last = range.start + k + 1 == range.end;
            match r {
                ARow::Head(ai) => {
                    let a = &self.remote.accounts[*ai];
                    let sub = format!("{} \u{b7} {}", a.username, self.account_summary(&a.id));
                    col = col.push(
                        list_row(a.label.clone())
                            .title_style(TITLE)
                            .subtitle(sub)
                            .no_divider()
                            .el(),
                    );
                }
                ARow::Err(e) => {
                    col = col.fixed(
                        60,
                        row(vec![])
                            .padding(Insets::new(0, MARGIN, 0, MARGIN))
                            .flex(1, label(e.clone(), CAPTION.color(INK)).lines(2).el())
                            .el(),
                    );
                }
                ARow::Cal(ci) => {
                    let i = &self.remote.infos[*ci];
                    let mut sub = format!(
                        "{} event{}",
                        i.event_count,
                        if i.event_count == 1 { "" } else { "s" }
                    );
                    if !i.writable {
                        sub.push_str(" \u{b7} read-only");
                    }
                    let mut lr = list_row(i.name.clone())
                        .subtitle(sub)
                        .leading(mark_view(*ci as u32 + 1).el())
                        .trailing(Trailing::Toggle(i.visible))
                        .on_tap(Msg::ToggleCal(i.id.clone()));
                    if last {
                        lr = lr.no_divider();
                    }
                    col = col.push(lr.el());
                }
                ARow::Actions(ai) => {
                    let id = self.remote.accounts[*ai].id.clone();
                    let sync = if syncing {
                        secondary("Syncing\u{2026}", Msg::SyncNow(id.clone()))
                    } else {
                        secondary("Sync now", Msg::SyncNow(id.clone()))
                    };
                    col = col.fixed(
                        BUTTON_H + S as u32,
                        row(vec![])
                            .gap(M)
                            .padding(Insets::new(S, MARGIN, S, MARGIN))
                            .flex(1, sync.el())
                            .flex(1, quiet("Remove account", Msg::AskRemove(id)).el())
                            .el(),
                    );
                }
                ARow::WindowBack => {
                    col = col.fixed(
                        72,
                        self.window_row(
                            "Months back",
                            self.settings.months_back,
                            0,
                            BACK_MAX,
                            Msg::WindowBack(-1),
                            Msg::WindowBack(1),
                        ),
                    )
                }
                ARow::WindowFwd => {
                    col = col.fixed(
                        72,
                        self.window_row(
                            "Months ahead",
                            self.settings.months_forward,
                            FWD_MIN,
                            FWD_MAX,
                            Msg::WindowForward(-1),
                            Msg::WindowForward(1),
                        ),
                    )
                }
            }
        }
        col = col.spacer();
        let mut body = column(vec![])
            .gap(S)
            .padding(Insets::new(0, 0, M, 0))
            .flex(1, col.el());
        if let Some(n) = &self.notice {
            body = body.push(
                row(vec![])
                    .padding(Insets::new(0, MARGIN, 0, MARGIN))
                    .flex(1, label(n.clone(), CAPTION).lines(2).center().el())
                    .el(),
            );
        }
        let mut foot = column(vec![])
            .gap(S)
            .padding(Insets::new(0, MARGIN, 0, MARGIN));
        if pages.len() > 1 {
            foot = foot.push(pager(self.acc_page, pages.len(), Msg::PagePrev, Msg::PageNext).el());
        }
        foot = foot.push(
            primary("Add account", Msg::AddAccount)
                .icon(Icon::Plus)
                .el(),
        );
        body = body.push(foot.el());
        app_frame(cx, "Calendar accounts", Msg::Back, body.el())
    }

    fn window_row(&self, name: &str, v: u32, lo: u32, hi: u32, dec: Msg, inc: Msg) -> El<Msg> {
        let b = |t: &str, m: Msg, _on: bool| secondary(t, m).el();
        row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .padding(Insets::new(0, MARGIN, 0, MARGIN))
            .flex(1, label(name, BODY).lines(1).el())
            .item(Size::Auto, b("-", dec, v > lo))
            .fixed(56, label(v.to_string(), TITLE).center().el())
            .item(Size::Auto, b("+", inc, v < hi))
            .el()
    }

    pub(super) fn remove_view(&self, cx: &Ctx, id: &str) -> El<Msg> {
        if let Some(p) = &self.probe {
            p.borrow_mut().screen = "remove-account";
        }
        let name = self
            .remote
            .accounts
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.label.clone())
            .unwrap_or_default();
        let col = column(vec![])
            .gap(XL)
            .padding(Insets::xy(MARGIN, XXL))
            .push(label(format!("Remove {name}?"), TITLE).lines(2).center().el())
            .push(
                label(
                    "The copies of this account's events are removed from this device. Nothing is deleted on the server: your calendars there stay as they are.",
                    BODY,
                )
                .lines(5)
                .center()
                .el(),
            )
            .push(primary("Remove account", Msg::ConfirmRemove).el())
            .push(secondary("Keep", Msg::Back).el())
            .spacer();
        app_frame(cx, "Remove account", Msg::Back, col.el())
    }

    pub(super) fn accounts_msg(&mut self, msg: Msg, now: i64) -> Flow {
        let content = Flow::Redraw(Change::Content);
        let screen = Flow::Redraw(Change::Screen);
        match msg {
            Msg::OpenAccounts => {
                self.ensure_warm();
                self.reload_remote();
                self.acc_page = 0;
                self.screen = Screen::Accounts;
                return screen;
            }
            Msg::AddAccount => {
                self.screen = Screen::AddAccount(Box::default());
                return screen;
            }
            Msg::ToggleCal(id) => {
                let vis = self
                    .remote
                    .infos
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.visible);
                if let (Some(v), Some(svc)) = (vis, self.remote.svc.clone()) {
                    if let Err(e) = svc.set_visible(&id, !v) {
                        self.notify(format!("Could not change it: {e}"), now);
                    }
                    self.reload_remote();
                }
            }
            Msg::SyncNow(acc) => {
                if self.syncing() {
                    self.notify("A sync is already running.".into(), now);
                } else {
                    self.start_sync(Some(&acc));
                }
            }
            Msg::AskRemove(id) => {
                self.screen = Screen::RemoveAccount(id);
                return screen;
            }
            Msg::ConfirmRemove => {
                if let Screen::RemoveAccount(id) = &self.screen {
                    let id = id.clone();
                    let res = match &self.remote.svc {
                        Some(s) => s.remove_account(&id).map_err(|e| e.to_string()),
                        None => Ok(()),
                    };
                    match res {
                        Ok(()) => self.reload_remote(),
                        Err(e) => {
                            self.notify(format!("Could not remove it: {e}"), now);
                            false
                        }
                    };
                }
                self.acc_page = 0;
                self.screen = Screen::Accounts;
                return screen;
            }
            Msg::WindowBack(d) | Msg::WindowForward(d) => {
                if matches!(msg, Msg::WindowBack(_)) {
                    self.settings.step_back(d);
                } else {
                    self.settings.step_forward(d);
                }
                self.settings.save(&self.data_dir);
                if let Some(s) = &self.remote.svc {
                    s.set_window(self.settings.months_back, self.settings.months_forward);
                }
            }
            _ => return Flow::Stay,
        }
        content
    }
}
