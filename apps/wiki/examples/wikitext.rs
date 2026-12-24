//! `cargo run -p rosie-wiki --example wikitext -- FILE PATH`: an article of a ZIM file as
//! the app reads it, one block to a line (links in [brackets]).

use rosie_wiki::doc::{Block, Inline};
use rosie_wiki::zim::Zim;

fn show(inl: &[Inline]) -> String {
    inl.iter()
        .map(|i| match i {
            Inline::Text {
                text,
                link: Some(_),
                ..
            } => format!("[{text}]"),
            Inline::Text { text, style, .. } if style.bold => format!("*{text}*"),
            Inline::Text { text, .. } => text.clone(),
            Inline::Image { src, w, h, .. } => format!("<img {src} {w}x{h}>"),
            Inline::Break => " / ".into(),
        })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let z = Zim::open(std::path::Path::new(&args[1])).expect("open");
    let e = z
        .lookup(&args[2])
        .and_then(|e| z.resolve(e))
        .expect("no such entry");
    let html = String::from_utf8_lossy(&z.read(&e).unwrap()).into_owned();
    let base = z.content_path(&e);
    let has = |src: &str| matches!(rosie_wiki::doc::target(&base, src), rosie_wiki::doc::Target::Page(p, _) if z.lookup(&p).is_some());
    let doc = rosie_wiki::html::article(&html, &e.title, &has);
    println!("TITLE {} ({} links)", doc.title, doc.links.len());
    for b in &doc.blocks {
        match b {
            Block::Heading { level, text } => println!("H{level} {}", show(text)),
            Block::Para(t) => println!("P  {}", show(t)),
            Block::Item {
                depth,
                marker,
                text,
            } => println!("LI {}{marker} {}", "  ".repeat(*depth as usize), show(text)),
            Block::Quote(t) => println!("Q  {}", show(t)),
            Block::Note(t) => println!("N  {}", show(t)),
            Block::Pre(t) => println!("PRE {t:?}"),
            Block::Rule => println!("--"),
            Block::Figure { src, w, h, caption } => println!("FIG {src} {w}x{h} {}", show(caption)),
            Block::Table(t) => {
                println!(
                    "TABLE facts={} cols={} caption={}",
                    t.facts,
                    t.columns(),
                    show(&t.caption)
                );
                for r in &t.rows {
                    println!(
                        "   | {}",
                        r.iter()
                            .map(|c| format!("{}{}", if c.head { "#" } else { "" }, show(&c.text)))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    );
                }
            }
        }
    }
}
