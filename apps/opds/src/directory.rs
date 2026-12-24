//! Public catalogs offered when adding one, so nobody has to type an address to start.

/// A catalog anyone can use.
pub struct Listed {
    pub title: &'static str,
    pub url: &'static str,
    pub about: &'static str,
}

pub const CATALOGS: &[Listed] = &[
    Listed {
        title: "Project Gutenberg",
        url: "https://m.gutenberg.org/ebooks.opds/",
        about: "Over 70,000 free books in the public domain",
    },
    Listed {
        title: "Standard Ebooks",
        url: "https://standardebooks.org/feeds/opds",
        about: "Carefully made public domain editions (needs a Patrons Circle login)",
    },
    Listed {
        title: "Wolne Lektury",
        url: "https://wolnelektury.pl/opds/",
        about: "Polish literature, free",
    },
    Listed {
        title: "Ebooks libres et gratuits",
        url: "https://www.ebooksgratuits.com/opds/",
        about: "French public domain books",
    },
    Listed {
        title: "Gallica",
        url: "https://gallica.bnf.fr/opds",
        about: "Bibliothèque nationale de France",
    },
    Listed {
        title: "unglue.it",
        url: "https://unglue.it/api/opds/",
        about: "Free-licensed and open-access books",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_address_is_usable() {
        for c in CATALOGS {
            assert!(
                crate::url::Url::parse(c.url).is_some_and(|u| u.scheme == "https"),
                "{}",
                c.url
            );
            assert!(!c.title.is_empty() && !c.about.is_empty());
        }
    }
}
