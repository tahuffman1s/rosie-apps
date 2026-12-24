//! Just enough of URLs for http and https: splitting, joining a relative reference onto a
//! base (RFC 3986, section 5), and turning what a person types into an address.

/// An absolute http(s) URL in parts. `path` starts with '/'; `query` is without the '?'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    /// `host` or `host:port`, lowercase.
    pub authority: String,
    pub path: String,
    pub query: Option<String>,
}

impl Url {
    /// Parse an absolute http or https URL (the fragment is dropped).
    pub fn parse(s: &str) -> Option<Url> {
        let s = s.trim();
        let (scheme, rest) = s.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let rest = rest.split('#').next().unwrap_or("");
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let authority = rest[..end]
            .rsplit('@')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let host = authority.split(':').next().unwrap_or("");
        if host.is_empty()
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'[' | b']'))
                && !authority.starts_with('[')
        {
            return None;
        }
        let tail = &rest[end..];
        let (path, query) = match tail.split_once('?') {
            Some((p, q)) => (p, Some(q.to_string())),
            None => (tail, None),
        };
        let path = if path.is_empty() {
            "/".to_string()
        } else {
            clean(path)
        };
        Some(Url {
            scheme,
            authority,
            path,
            query,
        })
    }

    /// The host without a port.
    pub fn host(&self) -> &str {
        if self.authority.starts_with('[') {
            return self
                .authority
                .split(']')
                .next()
                .map_or(&self.authority, |h| &self.authority[..h.len() + 1]);
        }
        self.authority.split(':').next().unwrap_or(&self.authority)
    }

    /// `scheme://authority`
    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.authority)
    }

    /// The reference `r` (absolute, scheme-relative, path-absolute or relative) seen from this URL.
    pub fn join(&self, r: &str) -> Option<Url> {
        let r = r.trim();
        let r = r.split('#').next().unwrap_or("");
        if r.is_empty() {
            return Some(self.clone());
        }
        if let Some(rest) = r.strip_prefix("//") {
            return Url::parse(&format!("{}://{rest}", self.scheme));
        }
        // Another scheme (`mailto:`, `javascript:`): not ours. A colon after a slash is a path.
        if let Some(colon) = r.find(':') {
            let before = &r[..colon];
            if !before.is_empty()
                && before
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
                && before.as_bytes()[0].is_ascii_alphabetic()
            {
                return Url::parse(r);
            }
        }
        let (path_part, query) = match r.split_once('?') {
            Some((p, q)) => (p, Some(q.to_string())),
            None => (r, None),
        };
        if path_part.is_empty() {
            return Some(Url {
                query,
                ..self.clone()
            });
        }
        let path = if path_part.starts_with('/') {
            clean(path_part)
        } else {
            let dir = &self.path[..self.path.rfind('/').map_or(0, |i| i + 1)];
            clean(&format!("{dir}{path_part}"))
        };
        Some(Url {
            scheme: self.scheme.clone(),
            authority: self.authority.clone(),
            path,
            query,
        })
    }
}

impl std::fmt::Display for Url {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}://{}{}", self.scheme, self.authority, self.path)?;
        match &self.query {
            Some(q) => write!(f, "?{q}"),
            None => Ok(()),
        }
    }
}

/// Remove `.` and `..` segments; spaces become `%20`.
fn clean(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let trailing = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    let mut p = format!("/{}", out.join("/"));
    if trailing && p.len() > 1 {
        p.push('/');
    }
    p.replace(' ', "%20")
}

/// `rel` resolved against `base`, as text; None when either is not usable.
pub fn join(base: &str, rel: &str) -> Option<String> {
    Url::parse(base)?.join(rel).map(|u| u.to_string())
}

/// What a person typed as an address: `example.com`, `example.com/blog`, `https://…`,
/// `feed://…`. None when it cannot be one (empty, spaces inside, no dot in the host).
pub fn from_input(input: &str) -> Option<Url> {
    let s = input.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return None;
    }
    let s = s
        .strip_prefix("feed://")
        .or_else(|| s.strip_prefix("feed:"))
        .unwrap_or(s);
    let with_scheme = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    let u = Url::parse(&with_scheme)?;
    let host = u.host();
    let ok = host == "localhost"
        || host.starts_with('[')
        || (host.contains('.') && !host.starts_with('.') && !host.ends_with('.'));
    ok.then_some(u)
}

/// A short form for lists: host and path without the scheme, `www.` and a trailing slash.
pub fn display(url: &str) -> String {
    let s = url.split_once("://").map_or(url, |(_, r)| r);
    let s = s.strip_prefix("www.").unwrap_or(s);
    s.trim_end_matches('/').to_string()
}

/// The host of a URL without `www.`; the input itself when it is not a URL.
pub fn host_of(url: &str) -> String {
    match Url::parse(url) {
        Some(u) => u
            .host()
            .strip_prefix("www.")
            .unwrap_or(u.host())
            .to_string(),
        None => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints() {
        let u = Url::parse("HTTPS://User@Example.COM:8443/a/b?x=1#frag").unwrap();
        assert_eq!(
            (
                u.scheme.as_str(),
                u.authority.as_str(),
                u.path.as_str(),
                u.query.as_deref()
            ),
            ("https", "example.com:8443", "/a/b", Some("x=1"))
        );
        assert_eq!(u.host(), "example.com");
        assert_eq!(u.origin(), "https://example.com:8443");
        assert_eq!(u.to_string(), "https://example.com:8443/a/b?x=1");
        assert_eq!(
            Url::parse("http://example.com").unwrap().to_string(),
            "http://example.com/"
        );
        assert_eq!(
            Url::parse("http://example.com?q=1").unwrap().to_string(),
            "http://example.com/?q=1"
        );
        for bad in [
            "",
            "example.com",
            "ftp://example.com/",
            "file:///etc/passwd",
            "https://",
            "https:///x",
            "javascript:alert(1)",
            "https://exa mple.com/",
        ] {
            assert!(Url::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn joins_like_rfc3986() {
        let b = "https://example.com/a/b/c?q=1";
        for (rel, want) in [
            ("d", "https://example.com/a/b/d"),
            ("./d", "https://example.com/a/b/d"),
            ("../d", "https://example.com/a/d"),
            ("../../../../d", "https://example.com/d"),
            ("/d/e", "https://example.com/d/e"),
            ("//other.org/x", "https://other.org/x"),
            ("http://other.org/x", "http://other.org/x"),
            ("?y=2", "https://example.com/a/b/c?y=2"),
            ("", "https://example.com/a/b/c?q=1"),
            ("#top", "https://example.com/a/b/c?q=1"),
            ("d/?z", "https://example.com/a/b/d/?z"),
            ("feed.xml#x", "https://example.com/a/b/feed.xml"),
            ("./a:b/c", "https://example.com/a/b/a:b/c"),
        ] {
            assert_eq!(join(b, rel).as_deref(), Some(want), "{rel}");
        }
        assert_eq!(join(b, "mailto:x@example.com"), None);
        assert_eq!(join(b, "javascript:void(0)"), None);
        assert_eq!(
            join("https://example.com", "feed"),
            Some("https://example.com/feed".into())
        );
    }

    #[test]
    fn typed_addresses() {
        assert_eq!(
            from_input(" example.com ").unwrap().to_string(),
            "https://example.com/"
        );
        assert_eq!(
            from_input("example.com/blog").unwrap().to_string(),
            "https://example.com/blog"
        );
        assert_eq!(
            from_input("http://example.com/feed.xml")
                .unwrap()
                .to_string(),
            "http://example.com/feed.xml"
        );
        assert_eq!(
            from_input("feed://example.com/rss").unwrap().to_string(),
            "https://example.com/rss"
        );
        assert_eq!(
            from_input("feed:https://example.com/rss")
                .unwrap()
                .to_string(),
            "https://example.com/rss"
        );
        assert_eq!(
            from_input("localhost:8080/x").unwrap().to_string(),
            "https://localhost:8080/x"
        );
        for bad in [
            "",
            "   ",
            "tech news",
            "example",
            ".com",
            "example.",
            "ftp://example.com",
        ] {
            assert!(from_input(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn short_forms() {
        assert_eq!(display("https://www.example.com/blog/"), "example.com/blog");
        assert_eq!(
            display("https://example.com/feed.xml?x=1"),
            "example.com/feed.xml?x=1"
        );
        assert_eq!(host_of("https://www.example.com/a"), "example.com");
        assert_eq!(host_of("nonsense"), "nonsense");
    }
}
