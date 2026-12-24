//! Keyword glossary: short explanations in plain words, built in (no network). These are
//! summaries for the table, not the Comprehensive Rules.

/// (keyword, what it means), sorted by keyword.
pub const KEYWORDS: &[(&str, &str)] = &[
    ("Adapt", "If this creature has no +1/+1 counters on it, put that many +1/+1 counters on it."),
    ("Affinity", "This spell costs 1 less to cast for each permanent you control of the named kind (often artifacts)."),
    ("Annihilator", "Whenever this creature attacks, the defending player sacrifices that many permanents."),
    ("Battle cry", "Whenever this creature attacks, each other attacking creature gets +1/+0 until end of turn."),
    ("Bestow", "You may cast this card for its bestow cost as an Aura that enchants a creature. It becomes a creature again if the creature it enchants leaves."),
    ("Blitz", "You may cast this for its blitz cost. If you do, it has haste and \u{201c}when this dies, draw a card\u{201d}, and you sacrifice it at the next end step."),
    ("Buyback", "You may pay the extra buyback cost as you cast this spell. If you do, put it into your hand instead of your graveyard as it resolves."),
    ("Cascade", "When you cast this spell, exile cards from the top of your library until you exile a nonland card that costs less. You may cast it without paying its mana cost. Put the rest on the bottom in a random order."),
    ("Changeling", "This card is every creature type."),
    ("Connive", "Draw a card, then discard a card. If you discarded a nonland card, put a +1/+1 counter on the conniving creature."),
    ("Convoke", "Your creatures can help cast this spell. Each creature you tap while casting it pays for 1 generic mana or one mana of that creature\u{2019}s color."),
    ("Crew", "Tap any number of creatures you control with total power at least the crew number: this Vehicle becomes an artifact creature until end of turn."),
    ("Cycling", "Pay the cycling cost and discard this card from your hand: draw a card."),
    ("Dash", "You may cast this for its dash cost. If you do, it has haste and returns to its owner\u{2019}s hand at the beginning of the next end step."),
    ("Deathtouch", "Any amount of damage this deals to a creature is enough to destroy it."),
    ("Defender", "This creature can\u{2019}t attack."),
    ("Delve", "Each card you exile from your graveyard while casting this spell pays for 1 generic mana."),
    ("Devoid", "This card has no color."),
    ("Discover", "Exile cards from the top of your library until you exile a nonland card with mana value at most the discover number. Cast it without paying its mana cost or put it into your hand. Put the rest on the bottom in a random order."),
    ("Disturb", "You may cast this card from your graveyard transformed for its disturb cost."),
    ("Double strike", "This creature deals both first-strike and regular combat damage."),
    ("Dredge", "If you would draw a card, you may instead mill that many cards and return this card from your graveyard to your hand."),
    ("Echo", "At the beginning of your upkeep, if this came under your control since the beginning of your last upkeep, sacrifice it unless you pay its echo cost."),
    ("Emerge", "You may cast this spell by sacrificing a creature and paying the emerge cost reduced by that creature\u{2019}s mana value."),
    ("Enchant", "This Aura can only be attached to the kind of object or player named."),
    ("Encore", "Pay the encore cost and exile this card from your graveyard: for each opponent, create a token copy that attacks that opponent this turn if able. The tokens gain haste; sacrifice them at the beginning of the next end step. Activate only as a sorcery."),
    ("Equip", "Pay the equip cost: attach this Equipment to target creature you control. Activate only as a sorcery."),
    ("Escape", "You may cast this card from your graveyard for its escape cost, which includes exiling other cards from your graveyard."),
    ("Evoke", "You may cast this spell for its evoke cost. If you do, it\u{2019}s sacrificed when it enters."),
    ("Exalted", "Whenever a creature you control attacks alone, that creature gets +1/+1 until end of turn."),
    ("Exploit", "When this creature enters, you may sacrifice a creature."),
    ("Explore", "Reveal the top card of your library. If it\u{2019}s a land, put it into your hand. Otherwise, put a +1/+1 counter on the exploring creature, then put the card back or into your graveyard."),
    ("Extort", "Whenever you cast a spell, you may pay one white or black mana. If you do, each opponent loses 1 life and you gain that much life."),
    ("Fabricate", "When this enters, put that many +1/+1 counters on it or create that many 1/1 colorless Servo artifact creature tokens."),
    ("Fear", "This creature can\u{2019}t be blocked except by artifact creatures and/or black creatures."),
    ("Fight", "Each of the two creatures deals damage equal to its power to the other."),
    ("First strike", "This creature deals combat damage before creatures without first strike."),
    ("Flanking", "Whenever a creature without flanking blocks this creature, the blocking creature gets -1/-1 until end of turn."),
    ("Flash", "You may cast this spell any time you could cast an instant."),
    ("Flashback", "You may cast this card from your graveyard for its flashback cost. Then exile it."),
    ("Flying", "This creature can\u{2019}t be blocked except by creatures with flying or reach."),
    ("Foretell", "During your turn, you may pay 2 and exile this card from your hand face down. Cast it on a later turn for its foretell cost."),
    ("Goad", "Until your next turn, the goaded creature attacks each combat if able and attacks a player other than you if able."),
    ("Haste", "This creature can attack and use tap abilities as soon as it comes under your control."),
    ("Hexproof", "This can\u{2019}t be the target of spells or abilities your opponents control."),
    ("Improvise", "Your artifacts can help cast this spell. Each artifact you tap while casting it pays for 1 generic mana."),
    ("Indestructible", "Damage and effects that say \u{201c}destroy\u{201d} don\u{2019}t destroy this. It can still be exiled, sacrificed or get -X/-X."),
    ("Infect", "This creature deals damage to creatures as -1/-1 counters and to players as poison counters. A player with ten poison counters loses."),
    ("Intimidate", "This creature can\u{2019}t be blocked except by artifact creatures and/or creatures that share a color with it."),
    ("Investigate", "Create a Clue token: an artifact with \u{201c}2, sacrifice this: draw a card\u{201d}."),
    ("Kicker", "You may pay the extra kicker cost as you cast this spell for a stronger effect."),
    ("Landfall", "An ability that triggers whenever a land enters under your control."),
    ("Lifelink", "Damage dealt by this also causes you to gain that much life."),
    ("Living weapon", "When this Equipment enters, create a 0/0 black Phyrexian Germ creature token, then attach this to it."),
    ("Madness", "If you discard this card, discard it into exile. When you do, cast it for its madness cost or put it into your graveyard."),
    ("Menace", "This creature can\u{2019}t be blocked except by two or more creatures."),
    ("Mill", "Put that many cards from the top of the library into the graveyard."),
    ("Miracle", "You may cast this card for its miracle cost when you draw it, if it\u{2019}s the first card you drew this turn."),
    ("Modular", "This enters with that many +1/+1 counters on it. When it dies, you may put its +1/+1 counters on target artifact creature."),
    ("Monarch", "The monarch draws a card at the beginning of their end step. Whenever a creature deals combat damage to the monarch, its controller becomes the monarch."),
    ("Morph", "You may cast this card face down as a 2/2 creature for 3. Turn it face up any time for its morph cost."),
    ("Mutate", "You may cast this for its mutate cost onto a non-Human creature you own, over or under it. The merged creature has the top card\u{2019}s characteristics and every ability from under it."),
    ("Myriad", "Whenever this creature attacks, for each opponent other than the defending player, you may create a token copy that\u{2019}s tapped and attacking that player. Exile the tokens at end of combat."),
    ("Ninjutsu", "Pay the ninjutsu cost and return an unblocked attacker you control to hand: put this card onto the battlefield from your hand tapped and attacking."),
    ("Overload", "You may cast this spell for its overload cost. If you do, change \u{201c}target\u{201d} in its text to \u{201c}each\u{201d}."),
    ("Partner", "You can have two commanders if both have partner."),
    ("Persist", "When this creature dies, if it had no -1/-1 counters on it, return it to the battlefield under its owner\u{2019}s control with a -1/-1 counter on it."),
    ("Phasing", "This phases in or out before you untap during each of your untap steps. While phased out, it\u{2019}s treated as though it doesn\u{2019}t exist."),
    ("Proliferate", "Choose any number of permanents and/or players, then give each another counter of each kind already there."),
    ("Protection", "This can\u{2019}t be damaged, enchanted, equipped, blocked or targeted by anything with the named quality."),
    ("Prowess", "Whenever you cast a noncreature spell, this creature gets +1/+1 until end of turn."),
    ("Reach", "This creature can block creatures with flying."),
    ("Rebound", "If you cast this spell from your hand, exile it as it resolves. At the beginning of your next upkeep, you may cast it from exile without paying its mana cost."),
    ("Regenerate", "The next time this creature would be destroyed this turn, it isn\u{2019}t. Instead tap it, remove all damage from it, and remove it from combat."),
    ("Riot", "This creature enters with your choice of a +1/+1 counter or haste."),
    ("Scry", "Look at that many cards from the top of your library, then put any number of them on the bottom and the rest on top in any order."),
    ("Shadow", "This creature can block or be blocked by only creatures with shadow."),
    ("Shroud", "This can\u{2019}t be the target of spells or abilities, including your own."),
    ("Skulk", "This creature can\u{2019}t be blocked by creatures with greater power."),
    ("Split second", "As long as this spell is on the stack, players can\u{2019}t cast spells or activate abilities that aren\u{2019}t mana abilities."),
    ("Storm", "When you cast this spell, copy it for each spell cast before it this turn. You may choose new targets for the copies."),
    ("Surveil", "Look at that many cards from the top of your library, then put any number of them into your graveyard and the rest back on top in any order."),
    ("Suspend", "Rather than cast this card from your hand, pay its suspend cost and exile it with that many time counters. At the beginning of your upkeep, remove a counter. When the last is removed, cast it without paying its mana cost."),
    ("Toxic", "Players dealt combat damage by this creature also get that many poison counters."),
    ("Trample", "This creature can deal excess combat damage to the player or planeswalker it\u{2019}s attacking."),
    ("Undying", "When this creature dies, if it had no +1/+1 counters on it, return it to the battlefield under its owner\u{2019}s control with a +1/+1 counter on it."),
    ("Unearth", "Pay the unearth cost: return this card from your graveyard to the battlefield. It gains haste. Exile it at the beginning of the next end step or if it would leave the battlefield. Activate only as a sorcery."),
    ("Vigilance", "Attacking doesn\u{2019}t cause this creature to tap."),
    ("Ward", "Whenever this becomes the target of a spell or ability an opponent controls, counter it unless that player pays the ward cost."),
    ("Wither", "This deals damage to creatures in the form of -1/-1 counters."),
];

/// The keywords found in `text` (whole words, any case) or named in `listed`, in glossary order.
pub fn find(text: &str, listed: &[String]) -> Vec<(&'static str, &'static str)> {
    let lower = text.to_lowercase();
    let in_text = |k: &str| {
        let k = k.to_lowercase();
        lower.match_indices(&k).any(|(at, _)| {
            let before = lower[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphabetic());
            let after = lower[at + k.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphabetic());
            before && after
        })
    };
    KEYWORDS
        .iter()
        .filter(|(k, _)| listed.iter().any(|l| l.eq_ignore_ascii_case(k)) || in_text(k))
        .copied()
        .collect()
}

/// The keywords matching `query` (any case): names that start with it, then names that contain
/// it, then keywords whose explanation mentions it. All of them for an empty query.
pub fn search(query: &str) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return KEYWORDS.to_vec();
    }
    let rank = |(k, t): &(&str, &str)| {
        let k = k.to_lowercase();
        if k.starts_with(&q) {
            Some(0)
        } else if k.contains(&q) {
            Some(1)
        } else if t.to_lowercase().contains(&q) {
            Some(2)
        } else {
            None
        }
    };
    let mut hits: Vec<(u8, (&str, &str))> = KEYWORDS
        .iter()
        .filter_map(|e| rank(e).map(|r| (r, *e)))
        .collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_puts_names_before_mentions() {
        let names = |q: &str| search(q).iter().map(|k| k.0).collect::<Vec<_>>();
        assert_eq!(names("").len(), KEYWORDS.len());
        assert_eq!(names("  FLY ")[0], "Flying");
        assert!(names("strike").starts_with(&["Double strike", "First strike"]));
        assert!(
            names("flying").len() > 1,
            "keywords that mention flying follow it"
        );
        assert!(names("qqzz").is_empty());
    }

    #[test]
    fn sorted_and_unique() {
        assert!(KEYWORDS
            .windows(2)
            .all(|w| w[0].0.to_lowercase() < w[1].0.to_lowercase()));
    }

    #[test]
    fn finds_whole_words_only() {
        let names = |t: &str, l: &[&str]| {
            find(t, &l.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                .iter()
                .map(|k| k.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("Flying, first strike, lifelink", &[]),
            ["First strike", "Flying", "Lifelink"]
        );
        assert_eq!(names("Flashback {2}{R}", &[]), ["Flashback"], "not Flash");
        assert_eq!(
            names("Equipped creature has haste and shroud.\nEquip {0}", &[]),
            ["Equip", "Haste", "Shroud"]
        );
        assert_eq!(names("", &["Ward", "Nonsense"]), ["Ward"]);
        assert!(names("Draw a card.", &[]).is_empty());
    }
}
