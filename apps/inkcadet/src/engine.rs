//! The engine (`cadet/`, SpaceCadetPinball), called from one thread: its state is global.

use std::ffi::{c_char, c_int, c_uint, CStr, CString};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::data::{Kind, Table};

extern "C" {
    fn cadet_stop();
    fn cadet_start(dir: *const c_char, file: *const c_char, kind: c_int, seed: c_uint) -> c_int;
    fn cadet_run(steps: c_int, ms: f32);
    fn cadet_screen(width: *mut c_int, height: *mut c_int) -> *const u32;
    fn cadet_drawn(rows: *mut Span);
    fn cadet_input(binding: c_int, down: c_int);
    fn cadet_pull(part: f32);
    fn cadet_pulled() -> f32;
    fn cadet_char(key: c_int);
    fn cadet_new_game(players: c_int);
    fn cadet_demo();
    fn cadet_launch();
    fn cadet_pause();
    fn cadet_state() -> c_int;
    fn cadet_text(which: c_int, rect: *mut c_int) -> *const c_char;
    fn cadet_layout(table_width: *mut c_int, rects: *mut c_int);
    fn cadet_new_score() -> c_int;
    fn cadet_get_score(place: c_int, name32: *mut c_char) -> c_int;
    fn cadet_set_score(place: c_int, name: *const c_char, score: c_int);
    fn cadet_clear_scores();
}

/// The engine's updates: 120 a second, as on the PC.
pub const STEP_MS: f32 = 1000.0 / 120.0;

/// What the player can do to the table, in the engine's order (`GameBindings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Left,
    Right,
    Plunger,
    /// Bump the table from the left, from the right, from below.
    BumpLeft,
    BumpRight,
    BumpUp,
}

impl Input {
    pub const ALL: [Input; 6] = [
        Input::Left,
        Input::Right,
        Input::Plunger,
        Input::BumpLeft,
        Input::BumpRight,
        Input::BumpUp,
    ];
    pub fn bit(self) -> u32 {
        1 << self as u32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// A game is on (not over).
    pub playing: bool,
    pub paused: bool,
    pub demo: bool,
    /// The engine could not go on with this data file.
    pub broken: bool,
}

/// The columns `from..to` of a row; none when `to <= from`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub from: i16,
    pub to: i16,
}

/// What was drawn of the table, a [`Span`] for each row.
pub type Drawn = [Span; crate::dots::H];

/// A place on the engine's picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Box4 {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    /// The table is the picture's columns `0..table`; the side panel is the rest.
    pub table: usize,
    /// Score, ball, player, info text, mission text.
    pub boxes: [Box4; 5],
}

/// A row of the high score table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Score {
    pub name: String,
    pub score: i32,
}

pub const PLACES: usize = 5;

static LIVE: AtomicBool = AtomicBool::new(false);

/// A loaded table. There is one at a time, and it stays on the thread it was started on.
pub struct Engine(PhantomData<*const ()>);

impl Engine {
    /// Load `table`. `None`: the file is not one the engine can play.
    pub fn start(table: &Table, seed: u32) -> Option<Engine> {
        assert!(!LIVE.swap(true, Ordering::SeqCst), "one table at a time");
        let e = Engine::load(table, seed);
        if e.is_none() {
            LIVE.store(false, Ordering::SeqCst);
        }
        e
    }

    fn load(table: &Table, seed: u32) -> Option<Engine> {
        let mut dir = table.path.parent()?.to_str()?.to_string();
        dir.push('/');
        let file = Path::new(table.path.file_name()?).to_str()?;
        let (dir, file) = (CString::new(dir).ok()?, CString::new(file).ok()?);
        let kind = match table.kind {
            Kind::SpaceCadet => 0,
            Kind::FullTilt => 1,
            Kind::Demo => 2,
        };
        // SAFETY: both strings outlive the call, and the engine copies them.
        let r = unsafe { cadet_start(dir.as_ptr(), file.as_ptr(), kind, seed) };
        if r != 0 {
            // SAFETY: frees whatever was made before the failure.
            unsafe { cadet_stop() };
            return None;
        }
        Some(Engine(PhantomData))
    }

    /// Run the table on by `steps` updates and draw it.
    pub fn run(&mut self, steps: u32) {
        // SAFETY: a table is loaded for as long as an `Engine` exists (here and below).
        unsafe { cadet_run(steps as c_int, STEP_MS) }
    }

    /// The picture as it was last drawn: 0xAARRGGBB, and its width.
    pub fn screen(&self) -> (&[u32], usize) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: the engine's picture is w * h and lives as long as the table; it is only
        // written by `run` and the other `&mut self` calls.
        unsafe {
            let p = cadet_screen(&mut w, &mut h);
            (
                std::slice::from_raw_parts(p, w as usize * h as usize),
                w as usize,
            )
        }
    }

    /// What of the picture was drawn since this was last asked.
    pub fn drawn(&mut self) -> Drawn {
        let mut rows = [Span::default(); crate::dots::H];
        // SAFETY: the engine writes its 416 rows of two 16-bit numbers.
        unsafe { cadet_drawn(rows.as_mut_ptr()) };
        rows
    }

    pub fn input(&mut self, input: Input, down: bool) {
        unsafe { cadet_input(input as c_int, down as c_int) }
    }

    /// Hold the plunger `part` (0 to 1) of the way down. The ball goes as hard as it is
    /// pulled when it is let go: `input(Input::Plunger, false)`.
    pub fn pull(&mut self, part: f32) {
        unsafe { cadet_pull(part) }
    }

    /// How far down the plunger is (0 to 1), whoever pulls it.
    pub fn pulled(&self) -> f32 {
        unsafe { cadet_pulled() }
    }

    /// A letter from a USB keyboard, for the game's own cheats.
    pub fn letter(&mut self, c: char) {
        if c.is_ascii_graphic() || c == ' ' {
            unsafe { cadet_char(c.to_ascii_lowercase() as c_int) }
        }
    }

    pub fn new_game(&mut self, players: u8) {
        unsafe { cadet_new_game(players as c_int) }
    }

    /// Start the demo, or end it.
    pub fn demo(&mut self) {
        unsafe { cadet_demo() }
    }

    pub fn launch(&mut self) {
        unsafe { cadet_launch() }
    }

    /// Pause, or go on.
    pub fn pause(&mut self) {
        unsafe { cadet_pause() }
    }

    pub fn state(&self) -> State {
        let s = unsafe { cadet_state() };
        State {
            playing: s & 1 != 0,
            paused: s & 2 != 0,
            demo: s & 4 != 0,
            broken: s & 8 != 0,
        }
    }

    /// The text in the info box (0) or the mission box (1).
    pub fn text(&self, which: usize) -> String {
        let mut r = [0; 4];
        // SAFETY: the text is the engine's until its next update; copied here.
        unsafe {
            let p = cadet_text(which as c_int, r.as_mut_ptr());
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().trim().to_string()
            }
        }
    }

    pub fn layout(&self) -> Layout {
        let (mut table, mut r) = (0, [0 as c_int; 20]);
        // SAFETY: 5 boxes of 4.
        unsafe { cadet_layout(&mut table, r.as_mut_ptr()) };
        let mut boxes = [Box4::default(); 5];
        for (b, r) in boxes.iter_mut().zip(r.chunks(4)) {
            let n = |i: usize| r[i].max(0) as usize;
            *b = Box4 {
                x: n(0),
                y: n(1),
                w: n(2),
                h: n(3),
            };
        }
        Layout {
            table: table.max(0) as usize,
            boxes,
        }
    }

    /// A game ended with a score for the table: it is put there; its place.
    pub fn new_score(&mut self) -> Option<usize> {
        usize::try_from(unsafe { cadet_new_score() }).ok()
    }

    /// The high scores, without the empty places.
    pub fn scores(&self) -> Vec<Score> {
        (0..PLACES)
            .filter_map(|i| {
                let mut name = [0 as c_char; 32];
                // SAFETY: the engine writes 32 bytes, the last of them 0.
                let score = unsafe { cadet_get_score(i as c_int, name.as_mut_ptr()) };
                name[31] = 0;
                let name = unsafe { CStr::from_ptr(name.as_ptr()) };
                (score >= 0).then(|| Score {
                    name: name.to_string_lossy().into_owned(),
                    score,
                })
            })
            .collect()
    }

    pub fn set_scores(&mut self, scores: &[Score]) {
        unsafe { cadet_clear_scores() };
        for (i, s) in scores.iter().take(PLACES).enumerate() {
            let name = CString::new(s.name.replace('\0', "")).unwrap_or_default();
            unsafe { cadet_set_score(i as c_int, name.as_ptr(), s.score) };
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: frees the table; nothing borrowed from it can outlive `self`.
        unsafe { cadet_stop() };
        LIVE.store(false, Ordering::SeqCst);
    }
}
