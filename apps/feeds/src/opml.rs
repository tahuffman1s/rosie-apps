//! OPML: the list format every feed reader imports and exports.

use crate::markup::{self, escape, Token};
use crate::store::Sub;

/// A feed named in an OPML file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub title: String,
    pub url: String,
    pub site_url: String,
}

/// The feeds in an OPML document (folders are flattened), in file order, each address once.
/// Only http and https addresses count.
pub fn parse(text: &str) -> Vec<Outline> {
    let mut out: Vec<Outline> = Vec::new();
    for t in markup::xml(text) {
        let Token::Open { name, attrs, .. } = t else {
            continue;
        };
        if name != "outline" {
            continue;
        }
        let get = |k: &str| markup::attr(&attrs, k).unwrap_or("").trim().to_string();
        let Some(url) = crate::url::Url::parse(&get("xmlurl")) else {
            continue;
        };
        let url = url.to_string();
        if out.iter().any(|o| o.url == url) {
            continue;
        }
        let title = [get("title"), get("text")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        out.push(Outline {
            title: crate::text::squash(&title),
            url,
            site_url: get("htmlurl"),
        });
    }
    out
}

/// The subscriptions as an OPML 2.0 document.
pub fn export(feeds: &[Sub]) -> String {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    <title>Feeds</title>\n  </head>\n  <body>\n");
    for f in feeds {
        s.push_str(&format!(
            "    <outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"",
            escape(&f.title),
            escape(&f.url)
        ));
        if !f.site_url.is_empty() {
            s.push_str(&format!(" htmlUrl=\"{}\"", escape(&f.site_url)));
        }
        s.push_str("/>\n");
    }
    s.push_str("  </body>\n</opml>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_flattened_and_junk_is_skipped() {
        let text = r#"<?xml version="1.0"?><opml version="1.0"><head><title>x</title></head><body>
            <outline text="News"><outline type="rss" text="A &amp; B" xmlUrl="https://a.example/feed" htmlUrl="https://a.example/"/>
            <outline text="Nested"><outline title="Titled" text="ignored" xmlUrl="http://b.example/rss.xml"></outline></outline></outline>
            <outline text="No address"/><outline text="Bad" xmlUrl="ftp://c.example/x"/><outline text="Twice" xmlUrl="https://a.example/feed"/>
            </body></opml>"#;
        let o = parse(text);
        assert_eq!(
            o,
            vec![
                Outline {
                    title: "A & B".into(),
                    url: "https://a.example/feed".into(),
                    site_url: "https://a.example/".into()
                },
                Outline {
                    title: "Titled".into(),
                    url: "http://b.example/rss.xml".into(),
                    site_url: String::new()
                },
            ]
        );
        assert!(parse("not opml at all").is_empty());
    }

    #[test]
    fn export_round_trips() {
        let feeds = vec![
            Sub {
                id: 1,
                title: "Q \"quoted\" <&>".into(),
                url: "https://a.example/feed?x=1&y=2".into(),
                site_url: "https://a.example/".into(),
                ..Sub::default()
            },
            Sub {
                id: 2,
                title: "Plain".into(),
                url: "https://b.example/rss".into(),
                ..Sub::default()
            },
        ];
        let o = parse(&export(&feeds));
        assert_eq!(o.len(), 2);
        assert_eq!(
            (
                o[0].title.as_str(),
                o[0].url.as_str(),
                o[0].site_url.as_str()
            ),
            (
                "Q \"quoted\" <&>",
                "https://a.example/feed?x=1&y=2",
                "https://a.example/"
            )
        );
        assert_eq!(o[1].title, "Plain");
    }
}
