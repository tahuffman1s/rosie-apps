//! Shared rig for the headless CalDAV UI tests: a temp root, the fake server, the app
//! wired to it, and a message-driven script (see `rosie_calendar::ui::probe`).
#![allow(dead_code)]

use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::{parse_script, run_with, AppEnv};
use rosie_calendar::caldav::http::Transport;
use rosie_calendar::caldav::{CalDav, Options, TransportFactory};
use rosie_calendar::store::Store;
use rosie_calendar::ui::probe::Probe;
use rosie_calendar::ui::{events_dir, sim_now, CalApp, Msg};
use std::path::PathBuf;
use std::sync::Arc;

pub struct Rig {
    pub root: tempfile::TempDir,
    /// Fail every network request (plain-upgrade tests).
    pub offline: bool,
}

pub fn real_factory() -> TransportFactory {
    Arc::new(|allow| crate::support::ureq_transport(allow).0)
}

pub fn offline_factory() -> TransportFactory {
    Arc::new(|_| {
        Arc::new(crate::support::FailingTransport(
            rosie_calendar::caldav::http::NetError::Offline,
        )) as Arc<dyn Transport>
    })
}

impl Rig {
    pub fn new() -> Rig {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("eros/calendar")).unwrap();
        std::fs::create_dir_all(root.path().join("data")).unwrap();
        Rig {
            root,
            offline: false,
        }
    }

    pub fn env(&self) -> AppEnv {
        let r = self.root.path().to_string_lossy().to_string();
        let d = self.root.path().join("data").to_string_lossy().to_string();
        AppEnv::from_lookup(move |k| match k {
            "ROSIE_SIM_ROOT" => Some(r.clone()),
            "ROSIE_APP_DATA" => Some(d.clone()),
            "ROSIE_PLATFORM" => Some("sim".into()),
            _ => None,
        })
    }

    pub fn events(&self) -> PathBuf {
        events_dir(&self.env())
    }

    pub fn data(&self) -> PathBuf {
        self.root.path().join("data")
    }

    pub fn app(&self) -> CalApp {
        let env = self.env();
        let store = Store::open(self.events()).unwrap();
        let f = if self.offline {
            offline_factory()
        } else {
            real_factory()
        };
        let opts = Options {
            now: sim_now,
            ..Options::default()
        };
        let svc = CalDav::open_with(&self.data().join("caldav"), &self.events(), f, opts).unwrap();
        CalApp::with_caldav(store, svc, &env)
    }

    /// Run the app for `seconds` ticks of virtual time. Every tick first settles (waits,
    /// in real time and bounded, until no warm-up, sync or account check is running), then
    /// delivers the next of `msgs`. So the outcome does not depend on the speed of the
    /// machine: the run fails if a message was left undelivered (budget too small) or a
    /// worker overran the settle limit.
    pub fn run(&self, msgs: Vec<Msg>, seconds: usize) -> (Probe, SimHandle) {
        let n = msgs.len();
        let mut app = self.app();
        let probe = app.probe();
        rosie_calendar::ui::probe::push(&probe, msgs);
        let (p, h) = headless_in(self.root.path());
        // At least two settling ticks after the last message.
        let seconds = seconds.max(n + 3);
        h.borrow_mut().script = parse_script(&"wait 1000\n".repeat(seconds)).unwrap();
        run_with(app, p, self.env()).unwrap();
        {
            let d = probe.borrow();
            assert!(
                d.inject.is_empty(),
                "{} of {n} messages undelivered in {seconds} ticks",
                d.inject.len()
            );
            assert!(
                !d.timed_out,
                "a background worker did not finish within the settle limit"
            );
        }
        (probe, h)
    }
}

pub fn type_text(s: &str) -> Vec<Msg> {
    s.chars()
        .map(|c| Msg::Key(rosie_app::rosie_ui::widget::KeyPress::Char(c)))
        .collect()
}
