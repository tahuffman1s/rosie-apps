//! The add-account form: server, user name, password (masked), plain-http switch,
//! Test connection / Add. The password lives only in `AddForm` and is wiped when the
//! form is dropped; it is never printed, logged or put in a message.

use super::*;
use rosie_app::app_frame;
use rosie_app::rosie_ui::theme::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Server,
    User,
    Pass,
}

#[derive(Clone, PartialEq, Eq)]
pub enum FormStatus {
    Idle,
    Working(String),
    Ok(String),
    Failed(String),
}

pub struct AddForm {
    pub server: String,
    pub user: String,
    pub pass: String,
    pub focus: Option<Field>,
    pub cursor: usize,
    pub kb: KeyboardState,
    pub allow_http: bool,
    pub status: FormStatus,
}

fn wipe(s: &mut String) {
    let mut b = std::mem::take(s).into_bytes();
    b.iter_mut().for_each(|x| *x = 0);
    std::hint::black_box(&b);
}

impl Drop for AddForm {
    fn drop(&mut self) {
        wipe(&mut self.pass);
    }
}

impl Default for AddForm {
    fn default() -> AddForm {
        AddForm {
            server: String::new(),
            user: String::new(),
            pass: String::new(),
            focus: None,
            cursor: 0,
            kb: KeyboardState::default(),
            allow_http: false,
            status: FormStatus::Idle,
        }
    }
}

impl AddForm {
    pub fn text_mut(&mut self, f: Field) -> &mut String {
        match f {
            Field::Server => &mut self.server,
            Field::User => &mut self.user,
            Field::Pass => &mut self.pass,
        }
    }

    pub fn focus_at(&mut self, f: Field, pos: Option<usize>) {
        self.focus = Some(f);
        let n = self.text_mut(f).chars().count();
        self.cursor = pos.unwrap_or(usize::MAX).min(n);
    }

    /// Apply a keyboard key to the focused field; Enter moves Server -> User -> Password
    /// -> done, Hide closes the keyboard.
    pub fn key(&mut self, k: KeyPress) {
        let Some(f) = self.focus else { return };
        let mut kb = self.kb;
        let mut cur = self.cursor;
        let out = kb.apply_at(k, self.text_mut(f), &mut cur);
        self.kb = kb;
        self.cursor = cur;
        match out {
            Some(KeyPress::Enter) => match f {
                Field::Server => self.focus_at(Field::User, None),
                Field::User => self.focus_at(Field::Pass, None),
                Field::Pass => self.focus = None,
            },
            Some(KeyPress::Hide) => self.focus = None,
            _ => {}
        }
    }
}

impl CalApp {
    pub(super) fn form_msg(&mut self, msg: Msg, now: i64) -> Flow {
        let _ = now;
        let Screen::AddAccount(f) = &mut self.screen else {
            return Flow::Stay;
        };
        match msg {
            Msg::FormFocus(fld, i) => f.focus_at(fld, Some(i)),
            Msg::Key(k) => f.key(k),
            Msg::FormToggleHttp => f.allow_http = !f.allow_http,
            Msg::FormTest | Msg::FormAdd => {
                if matches!(f.status, FormStatus::Working(_)) {
                    return Flow::Stay;
                }
                if f.server.trim().is_empty() {
                    f.status = FormStatus::Failed(
                        "Enter the server address or your e-mail address.".into(),
                    );
                } else if let Some(svc) = self.remote.svc.clone() {
                    f.status = FormStatus::Working("Contacting the server\u{2026}".into());
                    if msg == Msg::FormTest {
                        svc.start_test(&f.server, &f.user, &f.pass, f.allow_http);
                    } else {
                        svc.start_add_account(&f.server, &f.user, &f.pass, f.allow_http);
                    }
                } else {
                    f.status = FormStatus::Failed("Accounts are not available.".into());
                }
            }
            _ => return Flow::Stay,
        }
        Flow::Redraw(Change::Content)
    }

    pub(super) fn add_view(&self, cx: &Ctx, f: &AddForm) -> El<Msg> {
        let field = |fld: Field, value: &str, ph: &str| {
            let on = f.focus == Some(fld);
            let mut t = text_field(value, ph)
                .focused(on)
                .on_tap_at(move |i| Msg::FormFocus(fld, i))
                .masked(fld == Field::Pass);
            if on {
                t = t.cursor(f.cursor);
            }
            t
        };
        let status_text = match &f.status {
            FormStatus::Idle => String::new(),
            FormStatus::Working(s) | FormStatus::Ok(s) | FormStatus::Failed(s) => s.clone(),
        };
        if let Some(p) = &self.probe {
            let mut p = p.borrow_mut();
            p.screen = "add-account";
            p.form_status = status_text.clone();
        }
        let server = field(Field::Server, &f.server, "Server address or e-mail");
        let user = field(Field::User, &f.user, "User name");
        let pass = field(Field::Pass, &f.pass, "Password");
        if f.focus.is_some() {
            let last = f.focus == Some(Field::Pass);
            let col = column(vec![])
                .gap(S)
                .padding(Insets::new(S, MARGIN, 0, MARGIN))
                .fixed(FIELD_H, server.el())
                .fixed(FIELD_H, user.el())
                .fixed(FIELD_H, pass.el());
            // The fields keep the page margin; the keyboard goes edge to edge, as in every app.
            let col = column(vec![]).push(col.el()).spacer();
            let col = if cx.has_keyboard() {
                col
            } else {
                col.push(
                    keyboard(f.kb, Msg::Key)
                        .cursor_keys(true)
                        .enter_label(if last { "Done" } else { "Next" })
                        .el(),
                )
            };
            return app_frame(cx, "Add account", Msg::Back, col.el());
        }
        let caption = |s: &str, lines: usize| label(s, CAPTION).lines(lines).el();
        let mut col = column(vec![])
            .gap(6)
            .padding(Insets::new(S, MARGIN, M, MARGIN))
            .fixed(26, caption("Server address or e-mail", 1))
            .fixed(FIELD_H, server.el())
            .fixed(26, caption("User name", 1))
            .fixed(FIELD_H, user.el())
            .fixed(26, caption("Password", 1))
            .fixed(FIELD_H, pass.el())
            .fixed(
                BUTTON_H,
                row(vec![])
                    .gap(S)
                    .cross(Cross::Center)
                    .flex(
                        1,
                        label("Allow plain http (local servers only)", BODY)
                            .lines(1)
                            .el(),
                    )
                    .item(Size::Auto, toggle(f.allow_http, Msg::FormToggleHttp).el())
                    .el(),
            );
        if f.allow_http {
            col = col.fixed(
                72,
                label(
                    "Your password and calendar travel unencrypted. Use only on your own network.",
                    BODY,
                )
                .lines(2)
                .el(),
            );
        }
        col = col
            .fixed(
                92,
                caption(
                    "iCloud, Fastmail, Nextcloud and most providers need an app-specific password, created in the provider's account settings.",
                    3,
                ),
            )
            .fixed(30, caption("Google Calendar is not supported (it requires Google sign-in).", 1))
            .fixed(36, label(status_text, BODY.color(if matches!(f.status, FormStatus::Failed(_)) { INK } else { INK_2 })).lines(2).el())
            .spacer()
            .push(
                row(vec![])
                    .gap(M)
                    .flex(1, secondary("Test connection", Msg::FormTest).el())
                    .flex(1, primary("Add", Msg::FormAdd).el())
                    .el(),
            )
            .push(quiet("Cancel", Msg::Back).el());
        app_frame(cx, "Add account", Msg::Back, col.el())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosie_app::rosie_platform::Mods;
    use rosie_app::TypedKey;

    /// A password with a tilde: from the on-screen keyboard's symbol page and from a USB
    /// keyboard (Shift+grave on US, which the platform turns into '~').
    #[test]
    fn tilde_reaches_the_password() {
        let mut f = AddForm::default();
        f.focus = Some(Field::Pass);
        f.key(KeyPress::Char('~'));
        let mods = Mods {
            shift: true,
            ..Mods::default()
        };
        let k = TypedKey {
            code: 41,
            down: true,
            repeat: false,
            mods,
            ch: Some('~'),
            time_ms: 0,
        };
        f.key(k.key_press().expect("a typed tilde is text"));
        assert_eq!(f.pass, "~~");
    }
}
