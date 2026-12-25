//! What was typed into the address field: an address, or words to search for.

/// A search page made of plain HTML: it is there in a second where the usual one takes ten.
const SEARCH: &str = "https://html.duckduckgo.com/html/?q=";

/// The address to open for `typed`; `None` for nothing.
pub fn resolve(typed: &str) -> Option<String> {
    let t = typed.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if ["http://", "https://", "file:///"]
        .iter()
        .any(|s| lower.starts_with(s))
        || lower == "about:blank"
    {
        return Some(t.to_string());
    }
    // Anything else with a scheme (javascript:, data:, chrome:) is searched for, not run.
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let (name, port) = host
        .rsplit_once(':')
        .map_or((host, None), |(n, p)| (n, Some(p)));
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '.');
    let local = name.eq_ignore_ascii_case("localhost") || is_ipv4(name);
    // "3.14" is a number, "example.com" a name: the last part has a letter in it.
    let dotted = name.contains('.')
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .trim_end_matches('.')
            .rsplit('.')
            .next()
            .is_some_and(|l| l.chars().any(char::is_alphabetic));
    if !t.contains(char::is_whitespace) && plain && port_ok && (local || dotted) {
        // A machine at home rarely has a certificate.
        return Some(format!("{}://{t}", if local { "http" } else { "https" }));
    }
    Some(format!("{SEARCH}{}", encode(t)))
}

fn is_ipv4(s: &str) -> bool {
    s.parse::<std::net::Ipv4Addr>().is_ok()
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// What Rosie started the app with (`ROSIE_OPEN`): a link, or the path of a file.
pub fn from_rosie(target: &str) -> Option<String> {
    match target.strip_prefix('/') {
        Some(path) => Some(format!(
            "file:///{}",
            path.split('/')
                .map(encode_segment)
                .collect::<Vec<_>>()
                .join("/")
        )),
        None => resolve(target),
    }
}

fn encode_segment(s: &str) -> String {
    encode(s).replace('+', "%20")
}

/// The part of an address that says where one is: its host.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.strip_prefix("www.").unwrap_or(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_opened_and_words_searched_for() {
        let r = |s| resolve(s).unwrap();
        assert_eq!(r("example.com"), "https://example.com");
        assert_eq!(
            r(" en.wikipedia.org/wiki/E_Ink?x=1 "),
            "https://en.wikipedia.org/wiki/E_Ink?x=1"
        );
        assert_eq!(r("HTTP://Example.com/a"), "HTTP://Example.com/a");
        assert_eq!(r("192.168.1.4:8080/x"), "http://192.168.1.4:8080/x");
        assert_eq!(r("localhost:3000"), "http://localhost:3000");
        assert_eq!(r("e ink & paper"), format!("{SEARCH}e+ink+%26+paper"));
        assert_eq!(r("weather"), format!("{SEARCH}weather"));
        assert_eq!(r("3.14"), format!("{SEARCH}3.14"));
        assert_eq!(
            r("what is example.com"),
            format!("{SEARCH}what+is+example.com")
        );
        assert_eq!(resolve("  "), None);
    }

    #[test]
    fn scripts_and_inner_pages_are_not_addresses() {
        for s in [
            "javascript:alert(1)",
            "data:text/html,x",
            "chrome://settings",
            "a.b:x",
        ] {
            assert!(resolve(s).unwrap().starts_with(SEARCH), "{s}");
        }
    }

    #[test]
    fn what_rosie_hands_over() {
        assert_eq!(
            from_rosie("https://a.test/?q=1").unwrap(),
            "https://a.test/?q=1"
        );
        assert_eq!(
            from_rosie("/mnt/ext1/My notes/a#1.html").unwrap(),
            "file:///mnt/ext1/My%20notes/a%231.html"
        );
    }

    #[test]
    fn hosts() {
        assert_eq!(host("https://www.example.com/a"), "example.com");
        assert_eq!(host("https://example.com@evil.test/"), "evil.test");
        assert_eq!(host("about:blank"), "about:blank");
    }
}
