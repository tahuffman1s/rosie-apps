//! A live search, rulings and picture from Scryfall: `cargo run -p rosie-mtg --example fetch -- "delver of secrets"`
//! (`--curl` fetches with the curl program instead of the app's own client).

use std::sync::Arc;
use std::time::Duration;

use rosie_mtg::net::{Done, Job, Transport, UreqTransport, Worker};
use rosie_mtg::ui::demo::CurlTransport;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let curl = args
        .iter()
        .position(|a| a == "--curl")
        .map(|i| args.remove(i))
        .is_some();
    let q = args.pop().unwrap_or_else(|| "lightning bolt".into());
    let t: Arc<dyn Transport> = if curl {
        Arc::new(CurlTransport)
    } else {
        Arc::new(UreqTransport::default())
    };
    let w = Worker::new(t);
    let one = |job: Job| {
        w.request(job);
        w.poll(Some(Duration::from_secs(60))).remove(0)
    };
    let Done::Search(_, found) = one(Job::Search(q)) else {
        unreachable!()
    };
    let found = found.unwrap_or_else(|e| panic!("search: {}", e.message()));
    println!("{} of {} cards", found.cards.len(), found.total);
    for c in found.cards.iter().take(8) {
        println!("  {}  |  {}  |  {}", c.name(), c.type_line(), c.cost());
    }
    let Some(card) = found.cards.first() else {
        return;
    };
    for f in card.faces() {
        println!(
            "--- {} {} [{}] {}\n{}",
            f.name,
            f.mana_cost,
            f.type_line,
            f.stats(),
            f.oracle_text
        );
    }
    println!(
        "set {} ({}) #{} {} by {}; usd {:?}; legal: {:?}",
        card.set_name,
        card.set,
        card.collector_number,
        card.rarity,
        card.artist,
        card.prices.usd,
        card.legalities.get("commander")
    );
    let Done::Rulings(_, r) = one(Job::Rulings(card.id.clone())) else {
        unreachable!()
    };
    let r = r.unwrap_or_else(|e| panic!("rulings: {}", e.message()));
    println!("{} rulings", r.len());
    for x in r.iter().take(2) {
        println!("  {} {}: {}", x.published_at, x.source, x.comment);
    }
    for (i, img) in card.images().iter().enumerate() {
        let file = std::env::temp_dir().join(format!("mtg-fetch-{i}.jpg"));
        let _ = std::fs::remove_file(&file);
        let Done::Image(url, p) = one(Job::Image {
            url: img.large.clone(),
            file: file.clone(),
        }) else {
            unreachable!()
        };
        let p = p.unwrap_or_else(|e| panic!("picture: {}", e.message()));
        println!(
            "picture {}x{} from {url}, kept in {}",
            p.width,
            p.height,
            file.display()
        );
    }
}
