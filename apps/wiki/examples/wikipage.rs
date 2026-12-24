//! `cargo run -p rosie-wiki --example wikipage -- FILE PATH OUT [PAGE]`: a page of an
//! article as the app sets it, written as a PNG (825 x 1200, without the app's frame).

use std::cell::RefCell;
use std::rc::Rc;

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::text::Text;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx, Widget};
use rosie_app::rosie_ui::Rect;
use rosie_wiki::store::TextSize;
use rosie_wiki::ui::article::{PageView, Pictures, Reading};
use rosie_wiki::ui::page::Typo;
use rosie_wiki::zim::Zim;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let z = Rc::new(Zim::open(std::path::Path::new(&args[1])).expect("open"));
    let e = z
        .lookup(&args[2])
        .and_then(|e| z.resolve(e))
        .expect("no such entry");
    let html = String::from_utf8_lossy(&z.read(&e).unwrap()).into_owned();
    let base = z.content_path(&e);
    let t0 = std::time::Instant::now();
    let doc = rosie_wiki::html::article(&html, &e.title, &|src| Pictures::has(&z, &base, src));
    let parsed = t0.elapsed();
    let page: usize = args.get(4).and_then(|p| p.parse().ok()).unwrap_or(0);
    let reading = Rc::new(RefCell::new(Reading {
        doc: Rc::new(doc),
        pictures: Pictures::new(z.clone(), base),
        laid: None,
    }));
    let typo = Typo {
        size: TextSize::Medium,
        serif: true,
    };
    let mut text = Text::new();
    let mut c = Canvas::new(825, 1200);
    c.fill(PAPER);
    let mut v: PageView<()> = PageView {
        reading: reading.clone(),
        typo,
        page,
        prev: (),
        next: (),
        link: |_| (),
        r: Rect::new(0, 0, 0, 0),
    };
    let mut cx = Ctx { text: &mut text };
    let t1 = std::time::Instant::now();
    v.layout(
        &mut cx,
        Rect::new(MARGIN, 120, 825 - 2 * MARGIN as u32, 1200 - 120 - 8),
    );
    let first = t1.elapsed();
    reading.borrow_mut().laid.as_mut().unwrap().finish(cx.text);
    let all = t1.elapsed();
    v.draw(&mut cx, &mut c);
    let pages = reading.borrow().laid.as_ref().unwrap().pages.len();
    eprintln!("parse {parsed:?}, first page {first:?}, all {pages} pages {all:?}");
    let f = std::fs::File::create(&args[3]).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), c.width, c.height);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .unwrap()
        .write_image_data(&c.pixels)
        .unwrap();
}
