//! The app on Rosie's simulated panel, with a page painted by the test in the engine's place.

use eros_chromium::screen::{paint, Screen};
use eros_chromium::ui::{Browser, Msg, View};
use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::rosie_platform::{Key, Waveform};
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::widget::El;
use rosie_app::{parse_script, run_with, AppEnv, Ctx, Flow, RosieApp, TypedKey};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

const W: usize = 825;
const H: usize = 1050;
const TOP: usize = 112;

/// The app, with everything it was told written down.
struct Watched(Browser, Rc<RefCell<Vec<Msg>>>);

impl RosieApp for Watched {
    type Msg = Msg;
    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.0.view(cx)
    }
    fn update(&mut self, m: Msg, cx: &mut Ctx) -> Flow {
        self.1.borrow_mut().push(m.clone());
        self.0.update(m, cx)
    }
    fn key(&mut self, k: Key, cx: &mut Ctx) -> Option<Msg> {
        self.0.key(k, cx)
    }
    fn typed(&mut self, k: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        self.0.typed(k, cx)
    }
    fn devices_changed(&mut self, k: u8, p: u8, cx: &mut Ctx) -> Option<Msg> {
        self.0.devices_changed(k, p, cx)
    }
    fn swipe(&mut self, d: Dir, cx: &mut Ctx) -> Option<Msg> {
        self.0.swipe(d, cx)
    }
    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        self.0.tick(cx)
    }
    fn tick_every(&self) -> Option<Duration> {
        self.0.tick_every()
    }
}

/// Bands of every grey the panel has, so that dots and greys can be told apart.
fn picture() -> Vec<u8> {
    (0..W * H).map(|i| (i / W / 50 % 16 * 17) as u8).collect()
}

struct Ran {
    panel: SimHandle,
    msgs: Vec<Msg>,
}

impl Ran {
    fn row(&self, y: usize) -> Vec<u8> {
        self.panel.borrow().screen[y * W..(y + 1) * W].to_vec()
    }
    /// The page is on the panel in its greys.
    fn page_in_greys(&self) -> bool {
        (0..H).all(|y| {
            self.row(TOP + y)
                .iter()
                .all(|&v| v == (y / 50 % 16 * 17) as u8)
        })
    }
}

fn run(root: &Path, script: &str, set: impl FnOnce(&mut Browser)) -> Ran {
    let data = root.join("data");
    let env = AppEnv::from_lookup(|k| match k {
        "ROSIE_PLATFORM" => Some("sim".into()),
        "ROSIE_APP_DATA" => Some(data.display().to_string()),
        "ROSIE_BOOKS" => Some(root.join("books").display().to_string()),
        "ROSIE_APP_DIR" => Some(root.display().to_string()),
        _ => None,
    });
    let mut app = Browser::new(&env);
    let file = root.join("screen");
    let screen = Screen::create(&file, W as u32, H as u32).unwrap();
    paint(&file, W as u32, H as u32, 2, &picture());
    app.drew(screen);
    set(&mut app);
    let (platform, panel) = headless_in(root);
    let platform = app.paper.before(platform);
    panel.borrow_mut().script = parse_script(script).unwrap();
    let msgs = Rc::<RefCell<Vec<Msg>>>::default();
    assert_eq!(
        run_with(Watched(app, msgs.clone()), platform, env).unwrap(),
        0
    );
    if let Some(dir) = std::env::var_os("SHOTS") {
        let name = std::thread::current()
            .name()
            .unwrap_or("x")
            .replace(':', "_");
        panel
            .borrow()
            .save_png(&Path::new(&dir).join(format!("{name}.png")))
            .unwrap();
    }
    let msgs = msgs.borrow().clone();
    Ran { panel, msgs }
}

fn on_a_page(b: &mut Browser) {
    b.view = View::Page;
    b.page.url = "https://www.example.com/a".into();
    b.page.title = "An example".into();
    b.page.place = Some((0.0, 700.0, 4000.0));
}

#[test]
fn a_page_goes_out_in_dots_and_rests_in_greys() {
    let d = tempfile::tempdir().unwrap();
    let r = run(d.path(), "wait 4000", on_a_page);
    assert!(r.page_in_greys());
    let p = r.panel.borrow();
    let first = p.refreshes.iter().position(|r| {
        matches!(
            r.waveform,
            Waveform::Du | Waveform::Fast | Waveform::A2 | Waveform::Direct
        )
    });
    let grey = p
        .refreshes
        .iter()
        .rposition(|r| r.waveform == Waveform::Gl16);
    assert!(first.unwrap() < grey.unwrap(), "{:?}", p.refreshes);
    assert!(!p.game, "the panel sleeps when nothing moves");
    let sent = p.refreshes.len();
    drop(p);
    // And then nothing more is sent, however long somebody reads.
    let d = tempfile::tempdir().unwrap();
    let r = run(d.path(), "wait 40000", on_a_page);
    assert!(
        r.panel.borrow().refreshes.len() <= sent + 1,
        "only the minute in the status bar"
    );
}

#[test]
fn the_menu_over_the_page_and_back() {
    let d = tempfile::tempdir().unwrap();
    let r = run(d.path(), "wait 4000\nkey menu\nwait 500", on_a_page);
    assert!(r.msgs.contains(&Msg::Menu));
    assert!(!r.page_in_greys());
    // Nothing of the page is left between the rows of the menu.
    assert!(r.row(TOP + 1040).iter().all(|&v| v == 255));
    let d = tempfile::tempdir().unwrap();
    let r = run(
        d.path(),
        "wait 4000\nkey menu\nwait 500\nkey back\nwait 4000",
        on_a_page,
    );
    assert!(r.page_in_greys());
}

#[test]
fn sleep_brings_the_page_back() {
    let d = tempfile::tempdir().unwrap();
    let r = run(d.path(), "wait 4000\nkey power\nwait 3000", on_a_page);
    assert!(r.page_in_greys());
    let p = r.panel.borrow();
    assert!(
        p.refreshes
            .iter()
            .filter(|r| r.full && r.waveform == Waveform::Gc16 && r.rect.h == 1200)
            .count()
            >= 2
    );
}

#[test]
fn pages_turn_but_not_under_rosies_quick_settings() {
    let turns = |script: &str| {
        let d = tempfile::tempdir().unwrap();
        let m = run(d.path(), script, on_a_page).msgs;
        m.into_iter()
            .filter(|m| matches!(m, Msg::Turn(_) | Msg::Page(..)))
            .collect::<Vec<_>>()
    };
    assert_eq!(turns("swipe 400 900 400 300"), [Msg::Turn(1)]);
    assert_eq!(turns("swipe 400 300 400 900"), [Msg::Turn(-1)]);
    assert_eq!(
        turns("key pageforward\nkey pageback"),
        [Msg::Turn(1), Msg::Turn(-1)]
    );
    // From the top edge, also from the first rows of the page, and a tap on the status bar.
    assert_eq!(
        turns("swipe 400 10 400 600\nswipe 400 116 400 700\ntap 400 20"),
        []
    );
    // The next one down is the page's again.
    assert_eq!(
        turns("swipe 400 10 400 600\nswipe 400 300 400 900"),
        [Msg::Turn(-1)]
    );
    assert_eq!(turns("tap 300 412"), [Msg::Page(300, 300)]);
}

#[test]
fn the_spot_under_a_finger() {
    let d = tempfile::tempdir().unwrap();
    // The page is white there; the touch is dark at once.
    let r = run(d.path(), "wait 4000\ntap 400 882\nwait 60", on_a_page);
    let row = r.row(882);
    assert_ne!(row[400], row[100]);
}

#[test]
fn a_field_brings_the_keyboard_and_keeps_its_rows_free() {
    let d = tempfile::tempdir().unwrap();
    let r = run(d.path(), "wait 4000", |b| {
        on_a_page(b);
        b.page.editing = true;
    });
    for y in 0..675 {
        assert!(
            r.row(TOP + y)
                .iter()
                .all(|&v| v == (y / 50 % 16 * 17) as u8),
            "row {y} of the page"
        );
    }
    // Below it the keyboard: letters on white, not bands.
    assert!((850..1190).any(|y| r.row(y).contains(&0) && r.row(y).contains(&255)));
}

#[test]
fn addresses_start_and_errors() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("data")).unwrap();
    std::fs::write(
        d.path().join("data/bookmarks.tsv"),
        "https://a.test/\tFirst\nhttps://b.test/\tSecond\n",
    )
    .unwrap();
    // The start page's second bookmark.
    let r = run(d.path(), "tap 300 240\nwait 100", |_| {});
    assert!(
        r.msgs.contains(&Msg::Open("https://b.test/".into())),
        "{:?}",
        r.msgs
    );
    let d = tempfile::tempdir().unwrap();
    let r = run(d.path(), "tap 400 76\nwait 100", on_a_page);
    assert!(r.msgs.contains(&Msg::Edit));
    let d = tempfile::tempdir().unwrap();
    let r = run(d.path(), "wait 1000", |b| {
        on_a_page(b);
        b.page.error = Some("net::ERR_NAME_NOT_RESOLVED".into());
    });
    assert!(!r.page_in_greys());
}
