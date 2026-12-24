//! Run the feed discoverer against the real network:
//! `cargo run -p rosie-feeds --example discover -- nodejs.org/en/blog`
//!
//! Prints what it does and the feeds it finds, with their first articles.

use rosie_feeds::discover::discover;
use rosie_feeds::net::UreqTransport;

fn main() {
    let Some(input) = std::env::args().nth(1) else {
        eprintln!("usage: discover <site or feed address>");
        std::process::exit(2);
    };
    let t = UreqTransport::new();
    match discover(&t, &input, &|step| eprintln!("  {step}")) {
        Err(e) => {
            println!("error: {}", e.message());
            std::process::exit(1);
        }
        Ok(found) if found.is_empty() => println!("no feeds found"),
        Ok(found) => {
            for f in found {
                println!(
                    "{} [{} via {:?}] {} articles\n  {}",
                    f.title(),
                    f.feed.format.label(),
                    f.source,
                    f.feed.entries.len(),
                    f.url
                );
                for e in f.feed.entries.iter().take(3) {
                    println!("    - {} ({})", e.title, e.url);
                }
            }
        }
    }
}
