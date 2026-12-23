//! The canvas as a draw target of the [`embedded-graphics`](https://docs.rs/embedded-graphics)
//! crate (feature `embedded-graphics`): its shapes, fonts and pictures, and what is built
//! on them, drawn onto a [`Canvas`] with damage noted as for Tusche's own shapes.
//!
//! - [`Canvas::mono`]: black and white (`BinaryColor::On` is ink, as on paper).
//! - [`Canvas::dotted`]: greys (`Gray8`) as black and white dots, by the canvas's pattern.
//! - [`Canvas::greys`]: greys as they are, for what is shown in the panel's own greys.

use core::convert::Infallible;

use embedded_graphics_core::draw_target::DrawTarget;
use embedded_graphics_core::geometry::{OriginDimensions, Size};
use embedded_graphics_core::pixelcolor::{BinaryColor, Gray8, GrayColor, PixelColor};
use embedded_graphics_core::primitives::Rectangle;
use embedded_graphics_core::Pixel;

use crate::canvas::{Canvas, Ink};
use crate::panel::Rect;

/// The canvas in black and white.
pub struct Mono<'a>(&'a mut Canvas);

/// The canvas in greys: as dots, or as they are.
pub struct Greys<'a> {
    canvas: &'a mut Canvas,
    dots: bool,
}

impl Canvas {
    pub fn mono(&mut self) -> Mono<'_> {
        Mono(self)
    }

    pub fn dotted(&mut self) -> Greys<'_> {
        Greys {
            canvas: self,
            dots: true,
        }
    }

    pub fn greys(&mut self) -> Greys<'_> {
        Greys {
            canvas: self,
            dots: false,
        }
    }
}

fn rect(r: &Rectangle) -> Rect {
    Rect::new(r.top_left.x, r.top_left.y, r.size.width, r.size.height)
}

fn mono(c: BinaryColor) -> Ink {
    match c {
        BinaryColor::On => Ink::Black,
        BinaryColor::Off => Ink::White,
    }
}

impl Greys<'_> {
    fn ink(&self, c: Gray8) -> Ink {
        if self.dots {
            Ink::Dots(c.luma())
        } else {
            Ink::Grey(c.luma())
        }
    }
}

/// Dots one by one, those next to each other in a row and alike as one span.
fn draw<C: PixelColor>(
    canvas: &mut Canvas,
    pixels: impl IntoIterator<Item = Pixel<C>>,
    ink: impl Fn(C) -> Ink,
) {
    let mut run: Option<(i32, i32, i32, C)> = None;
    for Pixel(p, c) in pixels {
        match &mut run {
            Some((y, _, x1, colour)) if *y == p.y && *x1 == p.x && *colour == c => *x1 += 1,
            _ => {
                if let Some((y, x0, x1, colour)) = run.replace((p.y, p.x, p.x + 1, c)) {
                    canvas.span(y, x0, x1, ink(colour));
                }
            }
        }
    }
    if let Some((y, x0, x1, colour)) = run {
        canvas.span(y, x0, x1, ink(colour));
    }
}

impl OriginDimensions for Mono<'_> {
    fn size(&self) -> Size {
        Size::new(self.0.width() as u32, self.0.height() as u32)
    }
}

impl DrawTarget for Mono<'_> {
    type Color = BinaryColor;
    type Error = Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<BinaryColor>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Infallible> {
        draw(self.0, pixels, mono);
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: BinaryColor) -> Result<(), Infallible> {
        self.0.rect(rect(area), mono(color));
        Ok(())
    }

    fn clear(&mut self, color: BinaryColor) -> Result<(), Infallible> {
        self.0.fill(mono(color));
        Ok(())
    }
}

impl OriginDimensions for Greys<'_> {
    fn size(&self) -> Size {
        Size::new(self.canvas.width() as u32, self.canvas.height() as u32)
    }
}

impl DrawTarget for Greys<'_> {
    type Color = Gray8;
    type Error = Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Gray8>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Infallible> {
        let dots = self.dots;
        draw(self.canvas, pixels, |c: Gray8| {
            if dots {
                Ink::Dots(c.luma())
            } else {
                Ink::Grey(c.luma())
            }
        });
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Gray8) -> Result<(), Infallible> {
        let ink = self.ink(color);
        self.canvas.rect(rect(area), ink);
        Ok(())
    }

    fn clear(&mut self, color: Gray8) -> Result<(), Infallible> {
        let ink = self.ink(color);
        self.canvas.fill(ink);
        Ok(())
    }
}
