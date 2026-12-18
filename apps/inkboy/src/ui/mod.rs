//! The app: as soon as it starts, the console (`crate::console`) takes the screen and keeps
//! it until it is switched off.

pub mod demo;

use std::time::Duration;

use rosie_app::rosie_ui::widget::{spacer_el, El};
use rosie_app::{AppEnv, Ctx, Flow, RosieApp};

use crate::console::{self, Console, End};

#[derive(Clone, Debug)]
pub enum Msg {
    /// Switch the console on.
    Run,
}

pub struct InkApp {
    pub con: Console,
    /// The console ran (and the sim's script was used up).
    ran: bool,
}

impl InkApp {
    pub fn from_env(env: &AppEnv) -> InkApp {
        InkApp::with(Console::from_env(env))
    }

    pub fn with(con: Console) -> InkApp {
        InkApp { con, ran: false }
    }
}

impl RosieApp for InkApp {
    type Msg = Msg;

    fn view(&mut self, _cx: &Ctx) -> El<Msg> {
        spacer_el()
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Run if !self.ran => {
                self.ran = true;
                match console::run(&mut self.con, cx) {
                    End::Exit => Flow::Exit(0),
                    End::ScriptEnd => Flow::Stay,
                }
            }
            Msg::Run => Flow::Stay,
        }
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        (!self.ran).then_some(Msg::Run)
    }

    fn tick_every(&self) -> Option<Duration> {
        Some(Duration::from_millis(if self.ran { 3_600_000 } else { 1 }))
    }
}

