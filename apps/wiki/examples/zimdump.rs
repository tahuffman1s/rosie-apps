//! `cargo run -p rosie-wiki --example zimdump -- FILE [PATH | ?PREFIX]`: what the reader sees
//! in a ZIM file. Without a second argument: the facts of the file; with a path: that entry's
//! content; with `?prefix`: the titles that begin with it.

use rosie_wiki::zim::Zim;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let z = Zim::open(std::path::Path::new(&args[1])).expect("open");
    match args.get(2) {
        None => {
            println!(
                "version {}.{} entries {} articles {:?}",
                z.major,
                z.minor,
                z.entry_count(),
                z.article_count()
            );
            for k in [
                "Title",
                "Description",
                "Language",
                "Date",
                "Name",
                "Flavour",
                "Creator",
            ] {
                println!("{k}: {:?}", z.metadata(k));
            }
            let m = z.main_page();
            println!("main: {:?}", m.as_ref().map(|e| z.content_path(e)));
            // Every 37th entry: its path and what its content sums to (compare with libzim).
            for i in (0..z.entry_count()).step_by(37) {
                let e = z.entry(i).unwrap();
                if let Some(r) = z.resolve(e.clone()) {
                    let b = z.read(&r).unwrap_or_else(|x| panic!("{}: {x}", e.path));
                    let sum = b
                        .iter()
                        .fold(0u32, |a, c| a.wrapping_mul(31).wrapping_add(*c as u32));
                    println!("{} {} {} {sum}", e.ns as char, e.path, b.len());
                }
            }
        }
        Some(q) if q.starts_with('?') => {
            for h in z.suggest(&q[1..], 20) {
                println!("{} {}", h.index, h.title);
            }
        }
        Some(p) => {
            let e = z
                .lookup(p)
                .and_then(|e| z.resolve(e))
                .expect("no such entry");
            use std::io::Write;
            std::io::stdout().write_all(&z.read(&e).unwrap()).unwrap();
        }
    }
}
