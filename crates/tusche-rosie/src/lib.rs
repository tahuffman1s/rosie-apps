//! Rosie's display as a [Tusche](tusche) panel: the kinds of update Tusche knows, as
//! the display's waveforms; and Tusche's canvas over Rosie's.

use rosie_app::rosie_platform::{Frame, Rect, Refresh, Waveform};
use rosie_app::Ctx;
use tusche::{Full, Mode, Panel, Update};

/// The display's quickest mode of two levels: the fast one where the panel has it.
pub fn quickest(cx: &mut Ctx) -> Waveform {
    if cx.platform_mut().display.caps().fast {
        Waveform::Fast
    } else {
        Waveform::A2
    }
}

/// The mode for a tile's first change after it was shown in greys: the quickest modes
/// drive a dot only from black or white, so that change goes in the two-level mode that
/// drives from greys too.
pub fn leaving(quick: Waveform) -> Waveform {
    if matches!(quick, Waveform::A2 | Waveform::Fast) {
        Waveform::Du
    } else {
        quick
    }
}

/// Draw on Rosie's canvas with Tusche's: its shapes and letters, on the same dots.
pub fn on<R>(canvas: &mut rosie_app::rosie_ui::canvas::Canvas, draw: impl FnOnce(&mut tusche::Canvas) -> R) -> R {
    let mut c = tusche::Canvas::with_pixels(core::mem::take(&mut canvas.pixels), canvas.width as usize);
    let done = draw(&mut c);
    canvas.pixels = c.into_pixels();
    done
}

/// A Tusche rectangle as Rosie's.
pub fn rect(r: tusche::Rect) -> Rect {
    Rect::new(r.x, r.y, r.w, r.h)
}

/// Rosie's display, for a picture sent in `quick` while it moves.
pub struct Display<'a> {
    pub cx: &'a mut Ctx,
    pub quick: Waveform,
}

impl Display<'_> {
    /// The waveform an update of a kind goes out in, and whether it is a full one.
    pub fn waveform(&self, mode: Mode) -> (Waveform, bool) {
        match mode {
            Mode::Quick => (self.quick, false),
            Mode::Quick4 => (Waveform::Du4, false),
            Mode::Mono => (leaving(self.quick), false),
            Mode::Grey => (Waveform::Gl16, false),
            Mode::Flash => (Waveform::Gc16, true),
        }
    }
}

impl Panel for Display<'_> {
    fn present(&mut self, frame: &tusche::Frame, updates: &[Update]) -> Result<(), Full> {
        let list: Vec<Refresh> = updates
            .iter()
            .map(|u| {
                let (waveform, full) = self.waveform(u.mode);
                Refresh { rect: rect(u.rect), waveform, full }
            })
            .collect();
        let frame = Frame { width: frame.width as u32, height: frame.height as u32, pixels: frame.pixels };
        self.cx.platform_mut().display.present(&frame, &list).map_err(|_| Full)
    }
}
