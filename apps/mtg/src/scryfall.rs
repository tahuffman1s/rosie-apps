//! Scryfall's card API: addresses, the card model and parsing. No networking here.
//! Reference: https://scryfall.com/docs/api (cards/search, cards/:id/rulings).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

pub const API: &str = "https://api.scryfall.com";
/// A page of search results is up to 175 full card objects.
pub const MAX_SEARCH_BODY: usize = 6 << 20;
pub const MAX_RULINGS_BODY: usize = 512 << 10;
pub const MAX_IMAGE_BODY: usize = 3 << 20;
pub const MAX_SYMBOL_BODY: usize = 64 << 10;

/// A JSON null or a missing key is the default (Scryfall sends null for unknown values).
fn nul<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Images {
    #[serde(deserialize_with = "nul")]
    pub normal: String,
    #[serde(deserialize_with = "nul")]
    pub large: String,
}

/// One face of a card (a card without faces is its own single face).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Face {
    #[serde(deserialize_with = "nul")]
    pub name: String,
    #[serde(deserialize_with = "nul")]
    pub mana_cost: String,
    #[serde(deserialize_with = "nul")]
    pub type_line: String,
    #[serde(deserialize_with = "nul")]
    pub oracle_text: String,
    #[serde(deserialize_with = "nul")]
    pub flavor_text: String,
    #[serde(deserialize_with = "nul")]
    pub power: String,
    #[serde(deserialize_with = "nul")]
    pub toughness: String,
    #[serde(deserialize_with = "nul")]
    pub loyalty: String,
    #[serde(deserialize_with = "nul")]
    pub defense: String,
    #[serde(deserialize_with = "nul")]
    pub image_uris: Option<Images>,
}

impl Face {
    /// "3/4", "Loyalty 5" or "Defense 4"; empty for cards without such a box.
    pub fn stats(&self) -> String {
        if !self.power.is_empty() || !self.toughness.is_empty() {
            format!("{}/{}", self.power, self.toughness)
        } else if !self.loyalty.is_empty() {
            format!("Loyalty {}", self.loyalty)
        } else if !self.defense.is_empty() {
            format!("Defense {}", self.defense)
        } else {
            String::new()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prices {
    #[serde(deserialize_with = "nul")]
    pub usd: String,
    #[serde(deserialize_with = "nul")]
    pub usd_foil: String,
    #[serde(deserialize_with = "nul")]
    pub eur: String,
    #[serde(deserialize_with = "nul")]
    pub tix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    #[serde(deserialize_with = "nul")]
    pub id: String,
    /// The card's own values; for a card with faces most of these are empty.
    #[serde(flatten)]
    pub front: Face,
    #[serde(deserialize_with = "nul")]
    pub card_faces: Vec<Face>,
    #[serde(deserialize_with = "nul")]
    pub set: String,
    #[serde(deserialize_with = "nul")]
    pub set_name: String,
    #[serde(deserialize_with = "nul")]
    pub collector_number: String,
    #[serde(deserialize_with = "nul")]
    pub rarity: String,
    #[serde(deserialize_with = "nul")]
    pub artist: String,
    #[serde(deserialize_with = "nul")]
    pub released_at: String,
    #[serde(deserialize_with = "nul")]
    pub legalities: BTreeMap<String, String>,
    #[serde(deserialize_with = "nul")]
    pub prices: Prices,
    #[serde(deserialize_with = "nul")]
    pub reserved: bool,
    #[serde(deserialize_with = "nul")]
    pub edhrec_rank: Option<u32>,
    /// Keyword abilities, as Scryfall lists them.
    #[serde(deserialize_with = "nul")]
    pub keywords: Vec<String>,
}

impl Card {
    pub fn name(&self) -> &str {
        &self.front.name
    }

    /// The faces to show: the card's own, or the card itself.
    pub fn faces(&self) -> Vec<&Face> {
        if self.card_faces.is_empty() {
            vec![&self.front]
        } else {
            self.card_faces.iter().collect()
        }
    }

    /// Mana cost for a list row ("{1}{U} // {3}{U}" for a split card).
    pub fn cost(&self) -> String {
        if !self.front.mana_cost.is_empty() || self.card_faces.is_empty() {
            return self.front.mana_cost.clone();
        }
        let v: Vec<&str> = self
            .card_faces
            .iter()
            .map(|f| f.mana_cost.as_str())
            .filter(|c| !c.is_empty())
            .collect();
        v.join(" // ")
    }

    pub fn type_line(&self) -> String {
        if !self.front.type_line.is_empty() {
            return self.front.type_line.clone();
        }
        self.card_faces
            .iter()
            .map(|f| f.type_line.as_str())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" // ")
    }

    /// Image addresses, one per side that has its own picture (two for a double-faced card).
    pub fn images(&self) -> Vec<&Images> {
        let own: Vec<&Images> = self
            .card_faces
            .iter()
            .filter_map(|f| f.image_uris.as_ref())
            .collect();
        if own.is_empty() {
            self.front.image_uris.iter().collect()
        } else {
            own
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Ruling {
    #[serde(deserialize_with = "nul")]
    pub published_at: String,
    #[serde(deserialize_with = "nul")]
    pub source: String,
    #[serde(deserialize_with = "nul")]
    pub comment: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub cards: Vec<Card>,
    /// How many cards match in all (the list holds the first page).
    pub total: usize,
}

/// Percent-encode a query value.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Cards whose name (or, with Scryfall's syntax like `t:dragon c:r`, anything) matches.
pub fn search_url(query: &str) -> String {
    format!(
        "{API}/cards/search?q={}&unique=cards&order=name",
        encode(query.trim())
    )
}

/// Where Scryfall serves the picture of a symbol such as "W", "2/W" or "T"; None for what
/// cannot be one.
pub fn symbol_url(sym: &str) -> Option<String> {
    let code: String = sym
        .chars()
        .filter(|c| *c != '/')
        .collect::<String>()
        .to_uppercase();
    let ok = !code.is_empty() && code.len() <= 8 && code.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then(|| format!("https://svgs.scryfall.io/card-symbols/{code}.svg"))
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// The card with this Scryfall id; None unless it looks like one.
pub fn card_url(id: &str) -> Option<String> {
    is_id(id).then(|| format!("{API}/cards/{id}"))
}

/// One card object.
pub fn parse_card(body: &[u8]) -> Option<Card> {
    serde_json::from_slice::<Card>(body)
        .ok()
        .filter(|c| !c.name().is_empty())
}

/// None unless `id` looks like a Scryfall id (it goes into the path).
pub fn rulings_url(id: &str) -> Option<String> {
    is_id(id).then(|| format!("{API}/cards/{id}/rulings"))
}

#[derive(Deserialize)]
struct List {
    #[serde(default)]
    data: Vec<serde_json::Value>,
    #[serde(default)]
    total_cards: Option<usize>,
}

/// A search answer. Cards that cannot be read are left out; `query` orders the rest so an
/// exact name comes first, then names starting with it.
pub fn parse_search(body: &[u8], query: &str) -> Option<Found> {
    let list: List = serde_json::from_slice(body).ok()?;
    let mut cards: Vec<Card> = list
        .data
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Card>(v).ok())
        .filter(|c| !c.name().is_empty())
        .collect();
    let q = query.trim().to_lowercase();
    cards.sort_by_cached_key(|c| {
        let n = c.name().to_lowercase();
        if n == q {
            0
        } else if c.card_faces.iter().any(|f| f.name.to_lowercase() == q) {
            1
        } else if n.starts_with(&q) {
            2
        } else {
            3
        }
    });
    let total = list.total_cards.unwrap_or(cards.len()).max(cards.len());
    Some(Found { cards, total })
}

pub fn parse_rulings(body: &[u8]) -> Option<Vec<Ruling>> {
    let list: List = serde_json::from_slice(body).ok()?;
    Some(
        list.data
            .into_iter()
            .filter_map(|v| serde_json::from_value::<Ruling>(v).ok())
            .filter(|r| !r.comment.is_empty())
            .collect(),
    )
}

/// `details` of Scryfall's error object, if the body is one.
pub fn parse_error(body: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct E {
        details: String,
    }
    serde_json::from_slice::<E>(body).ok().map(|e| e.details)
}

/// Formats shown in the card's legality list, in this order, with their names.
pub const FORMATS: [(&str, &str); 10] = [
    ("commander", "Commander"),
    ("standard", "Standard"),
    ("pioneer", "Pioneer"),
    ("modern", "Modern"),
    ("legacy", "Legacy"),
    ("vintage", "Vintage"),
    ("pauper", "Pauper"),
    ("brawl", "Brawl"),
    ("historic", "Historic"),
    ("oathbreaker", "Oathbreaker"),
];

pub fn legality_text(v: &str) -> &'static str {
    match v {
        "legal" => "Legal",
        "banned" => "Banned",
        "restricted" => "Restricted",
        _ => "Not legal",
    }
}

/// "{2}{W/U}{T}" as its symbols: "2", "W/U", "T".
pub fn symbols(cost: &str) -> Vec<&str> {
    cost.split('{')
        .filter_map(|p| p.split_once('}').map(|(s, _)| s))
        .filter(|s| !s.is_empty())
        .collect()
}

/// "2026-12-12" stays as it is; anything else too. "wotc" is Wizards of the Coast.
pub fn ruling_source(s: &str) -> &str {
    match s {
        "wotc" => "Wizards of the Coast",
        "scryfall" => "Scryfall",
        o => o,
    }
}

pub fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
