//! Check the feed directory against the real network:
//! `cargo run -p rosie-feeds --example directory`
//!
//! Fetches every address of `directory.txt` with the app's own transport and parser and
//! prints the ones that do not answer with a feed. Exit status 1 when there are any.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use rosie_feeds::directory;
use rosie_feeds::net::{system_unix, UreqTransport};
use rosie_feeds::worker::{fetch_feed, FeedReq, Update};

fn main() {
    let all: Vec<(String, directory::Entry)> = directory::topics()
        .iter()
        .flat_map(|t| t.feeds.iter().map(|e| (t.name.clone(), e.clone())))
        .collect();
    let total = all.len();
    let queue = Arc::new(Mutex::new(VecDeque::from(all)));
    let bad = Arc::new(Mutex::new(Vec::new()));
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let (queue, bad) = (queue.clone(), bad.clone());
            std::thread::spawn(move || {
                let t = UreqTransport::new();
                loop {
                    let Some((topic, e)) = queue.lock().unwrap().pop_front() else {
                        break;
                    };
                    let req = FeedReq {
                        id: 0,
                        url: e.url.clone(),
                        etag: None,
                        last_modified: None,
                    };
                    let line = match fetch_feed(&t, &system_unix, &req) {
                        Ok(Update::Parsed { feed, .. }) if !feed.entries.is_empty() => {
                            println!(
                                "ok   {:3} articles  {} ({})",
                                feed.entries.len(),
                                e.name,
                                feed.title
                            );
                            continue;
                        }
                        Ok(Update::Parsed { .. }) => {
                            format!("EMPTY  [{topic}] {} {}", e.name, e.url)
                        }
                        Ok(Update::NotModified) => continue,
                        Err(err) => {
                            format!("FAIL   [{topic}] {} {}: {}", e.name, e.url, err.message())
                        }
                    };
                    bad.lock().unwrap().push(line);
                }
            })
        })
        .collect();
    for t in threads {
        let _ = t.join();
    }
    let mut bad = bad.lock().unwrap().clone();
    bad.sort();
    println!("\n{} of {total} feeds answer.", total - bad.len());
    for b in &bad {
        println!("{b}");
    }
    if !bad.is_empty() {
        std::process::exit(1);
    }
}
