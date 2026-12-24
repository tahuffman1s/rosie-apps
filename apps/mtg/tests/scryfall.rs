//! Parsing of Scryfall's formats. The fixtures are written by hand in Scryfall's shapes
//! (list of card objects, rulings list), including nulls and a card that cannot be used.

use rosie_mtg::scryfall::*;
use rosie_mtg::ui::demo::fixture_dir;

fn search(q: &str) -> Found {
    parse_search(
        &std::fs::read(fixture_dir().join("search.json")).unwrap(),
        q,
    )
    .unwrap()
}

#[test]
fn list_is_read_and_the_broken_card_left_out() {
    let f = search("");
    assert_eq!((f.cards.len(), f.total), (6, 6));
    let bolt = f
        .cards
        .iter()
        .find(|c| c.name() == "Lightning Bolt")
        .unwrap();
    assert_eq!(bolt.cost(), "{R}");
    assert_eq!(bolt.type_line(), "Instant");
    assert_eq!(
        bolt.front.oracle_text,
        "Lightning Bolt deals 3 damage to any target."
    );
    assert_eq!(bolt.legalities["commander"], "legal");
    assert_eq!(bolt.prices.usd, "1.20");
    assert_eq!(bolt.images().len(), 1);
    assert_eq!(bolt.faces().len(), 1);
}

#[test]
fn faces_nulls_and_stats() {
    let f = search("");
    let delver = f
        .cards
        .iter()
        .find(|c| c.name().starts_with("Delver"))
        .unwrap();
    assert_eq!(delver.faces().len(), 2);
    assert_eq!(delver.faces()[1].stats(), "3/2");
    assert_eq!(delver.cost(), "{U}");
    assert_eq!(delver.images().len(), 2, "each side has its own picture");
    assert!(delver.images()[1].large.contains("/back/"));
    let fire = f.cards.iter().find(|c| c.name() == "Fire // Ice").unwrap();
    assert_eq!(fire.cost(), "{1}{R} // {1}{U}");
    assert_eq!(fire.images().len(), 1, "a split card has one picture");
    assert_eq!(fire.prices.usd_foil, "", "null is empty");
    let jace = f
        .cards
        .iter()
        .find(|c| c.name().starts_with("Jace"))
        .unwrap();
    assert_eq!(jace.front.stats(), "Loyalty 3");
    assert_eq!(jace.edhrec_rank, Some(1450));
}

#[test]
fn best_name_match_comes_first() {
    assert_eq!(search("lightning helix").cards[0].name(), "Lightning Helix");
    assert_eq!(
        search("ICE").cards[0].name(),
        "Fire // Ice",
        "a face's name counts as exact"
    );
    let names: Vec<String> = search("lightning")
        .cards
        .iter()
        .take(3)
        .map(|c| c.name().to_string())
        .collect();
    assert_eq!(
        names,
        ["Lightning Bolt", "Lightning Greaves", "Lightning Helix"]
    );
}

#[test]
fn a_card_survives_being_saved() {
    let f = search("");
    let json = serde_json::to_vec(&f.cards).unwrap();
    let back: Vec<Card> = serde_json::from_slice(&json).unwrap();
    assert_eq!(back, f.cards);
}

#[test]
fn rulings_errors_and_junk() {
    let r = parse_rulings(&std::fs::read(fixture_dir().join("rulings.json")).unwrap()).unwrap();
    assert_eq!(r.len(), 3);
    assert_eq!(
        (r[0].published_at.as_str(), ruling_source(&r[0].source)),
        ("2020-08-07", "Wizards of the Coast")
    );
    let e = br#"{"object":"error","code":"not_found","status":404,"details":"No cards found."}"#;
    assert_eq!(parse_error(e).as_deref(), Some("No cards found."));
    assert!(parse_search(b"<html>", "x").is_none());
    assert_eq!(parse_search(b"{}", "x").unwrap().cards.len(), 0);
}

#[test]
fn addresses() {
    assert_eq!(search_url(" Jace, the \"mind\" "), "https://api.scryfall.com/cards/search?q=Jace%2C%20the%20%22mind%22&unique=cards&order=name");
    assert_eq!(
        search_url("séance"),
        "https://api.scryfall.com/cards/search?q=s%C3%A9ance&unique=cards&order=name"
    );
    assert_eq!(
        rulings_url("0000abcd-12ef").as_deref(),
        Some("https://api.scryfall.com/cards/0000abcd-12ef/rulings")
    );
    assert_eq!(rulings_url("../sets"), None);
    assert_eq!(rulings_url(""), None);
}

#[test]
fn symbols_and_words() {
    assert_eq!(symbols("{2}{W/U}{T}"), ["2", "W/U", "T"]);
    assert!(symbols("").is_empty());
    assert_eq!(legality_text("not_legal"), "Not legal");
    assert_eq!(legality_text("banned"), "Banned");
    assert_eq!(capitalised("mythic"), "Mythic");
}
