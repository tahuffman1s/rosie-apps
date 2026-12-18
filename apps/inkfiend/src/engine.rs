//! The engine (doomgeneric, in `doom/`) and what it asks of the app: the time, sleep, keys
//! and the picture.
//!
//! The engine is one per process and keeps its state in globals, so the bridge does too.
//! The app drives it: [`tick`] runs every game tic that is due (35 a second of game time)
//! and draws one picture, which [`frame`] then hands over.

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_uchar, CStr, CString};
use std::sync::Mutex;
use std::time::Instant;

use crate::dots::{H, W};

/// The engine's key codes (`doom/doomkeys.h`).
pub mod key {
    pub const RIGHT: u8 = 0xae;
    pub const LEFT: u8 = 0xac;
    pub const UP: u8 = 0xad;
    pub const DOWN: u8 = 0xaf;
    pub const ESCAPE: u8 = 27;
    pub const ENTER: u8 = 13;
    pub const TAB: u8 = 9;
    pub const BACKSPACE: u8 = 0x7f;
    pub const PAUSE: u8 = 0xff;
    pub const RSHIFT: u8 = 0x80 + 0x36;
    pub const RCTRL: u8 = 0x80 + 0x1d;
    pub const RALT: u8 = 0x80 + 0x38;
    pub const F1: u8 = 0x80 + 0x3b;
    pub const F11: u8 = 0x80 + 0x57;
    pub const F12: u8 = 0x80 + 0x58;
    /// The keys `doom/eros.c` binds the actions to.
    pub const FIRE: u8 = RCTRL;
    pub const USE: u8 = b' ';
    pub const RUN: u8 = RSHIFT;
    pub const STRAFE_LEFT: u8 = b',';
    pub const STRAFE_RIGHT: u8 = b'.';
    pub const PREV_WEAPON: u8 = b'[';
    pub const NEXT_WEAPON: u8 = b']';
    pub const MAP: u8 = TAB;
}

extern "C" {
    fn doomgeneric_Create(argc: c_int, argv: *mut *mut c_char);
    fn doomgeneric_Tick();
    fn eros_base_palette(out: *mut c_uchar) -> c_int;
    fn eros_screen() -> *const c_uchar;
    fn eros_controls();
    fn eros_in_menu() -> c_int;
    fn eros_gamestate() -> c_int;
    fn I_Quit();
    fn eros_set_config_dir(dir: *const c_char);
}

/// What the engine can stop with: an error it reports, or the player choosing Quit.
pub type Stop = Box<dyn FnMut(Option<&str>) + Send>;

struct Bridge {
    /// The sim's clock (ms), which only the script and the engine's sleeps move; `None`:
    /// the real one.
    virtual_ms: Option<u64>,
    started: Option<Instant>,
    /// Time taken out of the game's clock (the reader slept, a menu of the app was up).
    held_ms: u64,
    held_since: Option<u64>,
    /// Keys for the engine: (down, key).
    keys: VecDeque<(bool, u8)>,
    /// Keys let go of before the engine saw them down for a tic: they go up after the next
    /// [`tick`], or a quick tap would be down and up within one tic and do nothing.
    later: Vec<u8>,
    /// Keys down since the last tick.
    fresh: Vec<u8>,
    drawn: bool,
    stop: Option<Stop>,
}

static BRIDGE: Mutex<Bridge> = Mutex::new(Bridge {
    virtual_ms: None,
    started: None,
    held_ms: 0,
    held_since: None,
    keys: VecDeque::new(),
    later: Vec::new(),
    fresh: Vec::new(),
    drawn: false,
    stop: None,
});

fn bridge() -> std::sync::MutexGuard<'static, Bridge> {
    BRIDGE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Bridge {
    fn raw_ms(&mut self) -> u64 {
        match self.virtual_ms {
            Some(t) => t,
            None => self
                .started
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_millis() as u64,
        }
    }
    fn game_ms(&mut self) -> u64 {
        let raw = self.raw_ms();
        let held = self.held_ms + self.held_since.map_or(0, |s| raw.saturating_sub(s));
        raw.saturating_sub(held)
    }
}

/// Use the sim's clock, starting at `ms`.
pub fn use_virtual_clock(ms: u64) {
    bridge().virtual_ms = Some(ms);
}

/// The sim's clock moves on to `ms` (never back).
pub fn advance_to(ms: u64) {
    let mut b = bridge();
    if let Some(t) = b.virtual_ms.as_mut() {
        *t = (*t).max(ms);
    }
}

/// The clock the app runs by (ms): the real one, or the sim's.
pub fn now_ms() -> u64 {
    bridge().raw_ms()
}

/// The game's clock stands still (`true`) or goes on: while the reader sleeps, so that
/// waking up does not run the minutes it slept.
pub fn hold(on: bool) {
    let mut b = bridge();
    let raw = b.raw_ms();
    match (on, b.held_since) {
        (true, None) => b.held_since = Some(raw),
        (false, Some(s)) => {
            b.held_ms += raw.saturating_sub(s);
            b.held_since = None;
        }
        _ => {}
    }
}

/// A key goes down or up for the engine.
pub fn press(k: u8, down: bool) {
    let mut b = bridge();
    if down {
        b.fresh.push(k);
        b.keys.push_back((true, k));
    } else if b.fresh.contains(&k) {
        b.later.push(k);
    } else {
        b.keys.push_back((false, k));
    }
}

/// Start the engine with these arguments (the WAD files), keeping its settings and saves
/// in `dir`. Returns once it is ready to play: the title screen is up. `stop` is called
/// when it ends by itself.
pub fn start(args: &[String], dir: &std::path::Path, stop: Stop) {
    bridge().stop = Some(stop);
    let dir = CString::new(format!("{}/", dir.display())).unwrap_or_default();
    // SAFETY: the engine copies the string.
    unsafe { eros_set_config_dir(dir.as_ptr()) };
    let mut owned: Vec<CString> = std::iter::once("inkfiend".to_string())
        .chain(args.iter().cloned())
        .map(|a| CString::new(a).unwrap_or_default())
        .collect();
    // The engine keeps the pointers for its whole life.
    let mut argv: Vec<*mut c_char> = owned
        .iter_mut()
        .map(|a| a.as_ptr() as *mut c_char)
        .collect();
    argv.push(std::ptr::null_mut());
    let argc = owned.len() as c_int;
    std::mem::forget(owned);
    let argv = Box::leak(argv.into_boxed_slice());
    // SAFETY: the engine is started once, on this thread, with a NULL-terminated argv
    // that lives for the rest of the process.
    unsafe {
        doomgeneric_Create(argc, argv.as_mut_ptr());
        eros_controls();
    }
}

/// Run what is due of the game and draw a picture. Returns whether one was drawn.
pub fn tick() -> bool {
    // SAFETY: the engine is single-threaded and only ever called from the app's thread.
    unsafe { doomgeneric_Tick() };
    let mut b = bridge();
    let later = std::mem::take(&mut b.later);
    b.keys.extend(later.into_iter().map(|k| (false, k)));
    b.fresh.clear();
    std::mem::replace(&mut b.drawn, false)
}

/// The engine's last picture: [`W`] by [`H`] palette indices.
pub fn frame() -> &'static [u8] {
    // SAFETY: I_VideoBuffer is allocated once by the engine (I_InitGraphics) and lives for
    // the process; it is only written inside `tick`, on this thread.
    unsafe {
        let p = eros_screen();
        if p.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(p, W * H)
        }
    }
}

/// The game's base palette (768 bytes, RGB).
pub fn palette() -> Option<Vec<u8>> {
    let mut out = vec![0u8; 768];
    // SAFETY: `out` holds the 768 bytes the function writes.
    (unsafe { eros_base_palette(out.as_mut_ptr()) } != 0).then_some(out)
}

/// A menu of the engine is up.
pub fn in_menu() -> bool {
    // SAFETY: reads a global of the engine, on its thread.
    unsafe { eros_in_menu() != 0 }
}

/// The engine's state: 0 a level, 1 the tally after it, 2 the story, 3 the title and demos.
pub fn gamestate() -> i32 {
    // SAFETY: as above.
    unsafe { eros_gamestate() }
}

/// End the game as its menu's Quit does: its settings are written, then the app closes.
pub fn quit() -> ! {
    // SAFETY: the engine's own exit path, on its thread; it ends in `eros_quit`.
    unsafe { I_Quit() };
    stop(None)
}

/// The engine has ended: `stop` shows an error and tidies up, then the app closes. After
/// an error shown on the screen it closes as usual (0), else Rosie would say it failed.
fn stop(msg: Option<&str>) -> ! {
    let f = bridge().stop.take();
    let shown = f.is_some();
    if let Some(mut f) = f {
        f(msg);
    }
    std::process::exit(if msg.is_some() && !shown { 1 } else { 0 });
}

// What the engine calls (doom/doomgeneric.h, doom/eros.c).

#[no_mangle]
pub extern "C" fn DG_Init() {}

#[no_mangle]
pub extern "C" fn DG_DrawFrame() {
    bridge().drawn = true;
}

#[no_mangle]
pub extern "C" fn DG_SleepMs(ms: u32) {
    let mut b = bridge();
    match b.virtual_ms.as_mut() {
        Some(t) => *t += ms as u64,
        None => {
            drop(b);
            std::thread::sleep(std::time::Duration::from_millis(ms as u64));
        }
    }
}

#[no_mangle]
pub extern "C" fn DG_GetTicksMs() -> u32 {
    bridge().game_ms() as u32
}

/// # Safety
/// `pressed` and `key` point at an int and a byte the engine owns.
#[no_mangle]
pub unsafe extern "C" fn DG_GetKey(pressed: *mut c_int, key: *mut c_uchar) -> c_int {
    match bridge().keys.pop_front() {
        Some((down, k)) => {
            *pressed = down as c_int;
            *key = k;
            1
        }
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn DG_SetWindowTitle(_title: *const c_char) {}

/// # Safety
/// `msg` is a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn eros_error(msg: *const c_char) {
    let text = if msg.is_null() {
        String::new()
    } else {
        CStr::from_ptr(msg).to_string_lossy().into_owned()
    };
    eprintln!("engine error: {text}");
    stop(Some(text.trim()));
}

#[no_mangle]
pub extern "C" fn eros_quit() {
    stop(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_tap_is_down_for_a_tic() {
        // (Only the queue, not the engine.)
        press(7, true);
        press(7, false);
        {
            let b = bridge();
            assert_eq!(b.keys.iter().copied().collect::<Vec<_>>(), vec![(true, 7)]);
        }
        // What `tick` does after the engine ran.
        let mut b = bridge();
        let later = std::mem::take(&mut b.later);
        b.keys.extend(later.into_iter().map(|k| (false, k)));
        b.fresh.clear();
        assert_eq!(
            b.keys.iter().copied().collect::<Vec<_>>(),
            vec![(true, 7), (false, 7)]
        );
        b.keys.clear();
    }
}
