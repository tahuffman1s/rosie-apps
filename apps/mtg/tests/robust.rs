//! Whatever arrives from a file or the network, parsing must not panic: the release build
//! aborts on a panic in any thread.

use rosie_mtg::collection::Collection;
use rosie_mtg::{glossary, net, scryfall};

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// `base` with a few bytes changed, removed or cut off.
fn mangled(base: &[u8], r: &mut Rng) -> Vec<u8> {
    let mut b = base.to_vec();
    for _ in 0..1 + r.next(8) {
        if b.is_empty() {
            break;
        }
        let at = r.next(b.len() as u64) as usize;
        match r.next(4) {
            0 => b[at] = r.next(256) as u8,
            1 => {
                b.remove(at);
            }
            2 => b.truncate(at),
            _ => b.insert(
                at,
                [b'"', b',', b'\n', b'{', b'}', 0xff, b'\r', b'\\'][r.next(8) as usize],
            ),
        }
    }
    b
}

#[test]
fn mangled_input_never_panics() {
    let csv = include_bytes!("fixtures/manabox.csv");
    let search = include_bytes!("fixtures/search.json");
    let rulings = include_bytes!("fixtures/rulings.json");
    let jpg = include_bytes!("fixtures/card.jpg");
    let mut r = Rng(0x2545F4914F6CDD1D);
    for _ in 0..3000 {
        let _ = Collection::from_manabox(&mangled(csv, &mut r), "x.csv");
        let s = mangled(search, &mut r);
        if let Some(f) = scryfall::parse_search(&s, "light") {
            for c in &f.cards {
                let text: String = c.faces().iter().map(|f| f.oracle_text.as_str()).collect();
                let _ = glossary::find(&text, &c.keywords);
                let _ = scryfall::symbols(&text);
            }
        }
        let _ = scryfall::parse_card(&s);
        let _ = scryfall::parse_rulings(&mangled(rulings, &mut r));
    }
    for _ in 0..300 {
        let _ = net::decode_jpeg(&mangled(jpg, &mut r));
    }
}

#[test]
fn odd_text_never_panics() {
    for t in [
        "",
        "{",
        "}",
        "{{W}",
        "{W",
        "{½}{∞}",
        "İstanbul flying ǅ",
        "ﬂying ẞtrike",
        "{T}: Add {1000000}.",
        "\u{feff}Name,Quantity\n\"a\nb\",x",
    ] {
        let _ = glossary::find(t, &[t.to_string()]);
        let _ = glossary::search(t);
        let _ = scryfall::symbols(t);
        let _ = scryfall::symbol_url(t);
        let _ = scryfall::search_url(t);
        let _ = Collection::from_manabox(t.as_bytes(), t);
        let c = Collection::from_manabox(include_bytes!("fixtures/manabox.csv"), "x").unwrap();
        let _ = c.filter(t);
        let _ = c.owned(t);
    }
}
