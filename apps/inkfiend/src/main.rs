//! Inkfiend's entry point: as soon as the app starts, its loop (`run`) takes the screen
//! and keeps it until the app closes.

use std::time::Duration;

use inkfiend::run::{self, End};
use rosie_app::rosie_ui::widget::{spacer_el, El};
use rosie_app::{Ctx, Flow, RosieApp};

#[derive(Clone, Debug)]
enum Msg {
    Run,
}

struct App {
    ran: bool,
}

impl RosieApp for App {
    type Msg = Msg;

    fn view(&mut self, _cx: &Ctx) -> El<Msg> {
        spacer_el()
    }

    fn update(&mut self, _msg: Msg, cx: &mut Ctx) -> Flow {
        if self.ran {
            return Flow::Stay;
        }
        self.ran = true;
        match run::run(cx) {
            End::Exit => Flow::Exit(0),
            End::ScriptEnd => Flow::Stay,
        }
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        (!self.ran).then_some(Msg::Run)
    }

    fn tick_every(&self) -> Option<Duration> {
        Some(Duration::from_millis(if self.ran { 3_600_000 } else { 1 }))
    }
}

fn main() {
    rosie_app::run(App { ran: false })
}
