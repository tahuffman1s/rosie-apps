//! WebDAV/CalDAV XML: request bodies and a namespace-aware multistatus parser.
//!
//! The parser matches elements by (namespace URI, local name), so `D:`, `d:`,
//! `ns0:` and default-namespace documents all work. Properties are only read from
//! `propstat` blocks with a 2xx status, so servers that send a 200 block plus a 404
//! block for unknown properties are handled. Hrefs are returned as sent; compare
//! them with [`super::util::canon_href`].

use super::http::NetError;
use roxmltree::{Document, Node};

pub const NS_DAV: &str = "DAV:";
pub const NS_CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
pub const NS_APPLE: &str = "http://apple.com/ns/ical/";
pub const NS_CS: &str = "http://calendarserver.org/ns/";

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n";
const NS_DECL: &str = "xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\" xmlns:A=\"http://apple.com/ns/ical/\" xmlns:CS=\"http://calendarserver.org/ns/\"";

/// Escape text for XML content or attribute values.
pub fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c => o.push(c),
        }
    }
    o
}

fn propfind(props: &str) -> String {
    format!("{HEAD}<D:propfind {NS_DECL}><D:prop>{props}</D:prop></D:propfind>")
}

/// First discovery probe: who am I, where is my home set, is this a calendar.
pub fn propfind_discover() -> String {
    propfind("<D:current-user-principal/><C:calendar-home-set/><D:resourcetype/><D:displayname/>")
}

/// Ask a principal resource for its calendar-home-set.
pub fn propfind_home_set() -> String {
    propfind("<C:calendar-home-set/><D:displayname/>")
}

/// Depth 1 on the home set: one entry per calendar with everything the UI shows.
pub fn propfind_calendars() -> String {
    propfind(
        "<D:resourcetype/><D:displayname/><A:calendar-color/><CS:getctag/><D:sync-token/>\
<C:supported-calendar-component-set/><D:current-user-privilege-set/>",
    )
}

/// Depth 0 on one resource: its etag.
pub fn propfind_etag() -> String {
    propfind("<D:getetag/>")
}

/// Depth 0 on a calendar: change markers only.
pub fn propfind_state() -> String {
    propfind("<CS:getctag/><D:sync-token/>")
}

/// `calendar-query` for VEVENTs overlapping `[start, end)` (unix seconds), etags only.
pub fn calendar_query(start: i64, end: i64) -> String {
    format!(
        "{HEAD}<C:calendar-query {NS_DECL}><D:prop><D:getetag/></D:prop><C:filter>\
<C:comp-filter name=\"VCALENDAR\"><C:comp-filter name=\"VEVENT\"><C:time-range start=\"{}\" end=\"{}\"/>\
</C:comp-filter></C:comp-filter></C:filter></C:calendar-query>",
        super::util::fmt_utc(start),
        super::util::fmt_utc(end)
    )
}

/// `calendar-multiget` for the given hrefs (escaped here), etag and data.
pub fn multiget(hrefs: &[String]) -> String {
    let mut s = format!(
        "{HEAD}<C:calendar-multiget {NS_DECL}><D:prop><D:getetag/><C:calendar-data/></D:prop>"
    );
    for h in hrefs {
        s.push_str("<D:href>");
        s.push_str(&xml_escape(h));
        s.push_str("</D:href>");
    }
    s.push_str("</C:calendar-multiget>");
    s
}

/// `sync-collection` (level 1, etags). `token` None or empty asks for everything.
pub fn sync_collection(token: Option<&str>) -> String {
    format!(
        "{HEAD}<D:sync-collection {NS_DECL}><D:sync-token>{}</D:sync-token><D:sync-level>1</D:sync-level>\
<D:prop><D:getetag/></D:prop></D:sync-collection>",
        xml_escape(token.unwrap_or(""))
    )
}

/// Properties of one response (2xx propstats only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Props {
    pub is_calendar: bool,
    pub is_collection: bool,
    pub displayname: Option<String>,
    pub color: Option<String>,
    pub ctag: Option<String>,
    pub sync_token: Option<String>,
    pub etag: Option<String>,
    pub calendar_data: Option<String>,
    pub principal: Option<String>,
    pub home_set: Option<String>,
    /// Upper-case component names; `None` when the property was not reported.
    pub components: Option<Vec<String>>,
    /// Privilege element names (`write`, `all`, ...); `None` when not reported.
    pub privileges: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub href: String,
    /// Status of the response element itself (sync-collection: 404 = deleted).
    pub status: Option<u16>,
    pub props: Props,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Multistatus {
    pub responses: Vec<Response>,
    /// Top-level `sync-token` (sync-collection replies).
    pub sync_token: Option<String>,
}

fn is(n: &Node, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(ns)
}

fn text_of(n: &Node) -> String {
    let mut s = String::new();
    for d in n.descendants() {
        if d.is_text() {
            s.push_str(d.text().unwrap_or(""));
        }
    }
    s
}

fn child_href(n: &Node) -> Option<String> {
    n.children()
        .find(|c| is(c, NS_DAV, "href"))
        .map(|c| text_of(&c).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// `HTTP/1.1 207 Multi-Status` to 207.
pub fn parse_status_line(s: &str) -> Option<u16> {
    s.split_whitespace().nth(1)?.parse().ok()
}

fn read_prop(p: &Node, out: &mut Props) {
    for n in p.children().filter(|c| c.is_element()) {
        let ns = n.tag_name().namespace().unwrap_or("");
        let name = n.tag_name().name();
        let txt = || Some(text_of(&n).trim().to_string());
        match (ns, name) {
            (NS_DAV, "resourcetype") => {
                for c in n.children().filter(|c| c.is_element()) {
                    if is(&c, NS_CALDAV, "calendar") {
                        out.is_calendar = true;
                    }
                    if is(&c, NS_DAV, "collection") {
                        out.is_collection = true;
                    }
                }
            }
            (NS_DAV, "displayname") => out.displayname = txt(),
            (NS_APPLE, "calendar-color") => out.color = txt().filter(|s| !s.is_empty()),
            (NS_CS, "getctag") => out.ctag = txt().filter(|s| !s.is_empty()),
            (NS_DAV, "sync-token") => out.sync_token = txt().filter(|s| !s.is_empty()),
            (NS_DAV, "getetag") => out.etag = txt().filter(|s| !s.is_empty()),
            (NS_CALDAV, "calendar-data") => out.calendar_data = Some(text_of(&n)),
            (NS_DAV, "current-user-principal") => out.principal = child_href(&n),
            (NS_CALDAV, "calendar-home-set") => out.home_set = child_href(&n),
            (NS_CALDAV, "supported-calendar-component-set") => {
                out.components = Some(
                    n.children()
                        .filter(|c| is(c, NS_CALDAV, "comp"))
                        .filter_map(|c| c.attribute("name").map(|s| s.to_ascii_uppercase()))
                        .collect(),
                );
            }
            (NS_DAV, "current-user-privilege-set") => {
                let mut v = vec![];
                for pr in n.children().filter(|c| is(c, NS_DAV, "privilege")) {
                    for k in pr.children().filter(|c| c.is_element()) {
                        v.push(k.tag_name().name().to_string());
                    }
                }
                out.privileges = Some(v);
            }
            _ => {}
        }
    }
}

/// Parse a `multistatus` document.
pub fn parse_multistatus(xml: &str) -> Result<Multistatus, NetError> {
    let doc = Document::parse(xml.trim_start_matches('\u{feff}').trim())
        .map_err(|e| NetError::Protocol(format!("bad XML ({e})")))?;
    let root = doc.root_element();
    if !is(&root, NS_DAV, "multistatus") {
        return Err(NetError::Protocol("not a multistatus reply".into()));
    }
    let mut ms = Multistatus::default();
    for n in root.children().filter(|c| c.is_element()) {
        if is(&n, NS_DAV, "sync-token") {
            ms.sync_token = Some(text_of(&n).trim().to_string()).filter(|s| !s.is_empty());
        } else if is(&n, NS_DAV, "response") {
            let hrefs: Vec<String> = n
                .children()
                .filter(|c| is(c, NS_DAV, "href"))
                .map(|c| text_of(&c).trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let status = n
                .children()
                .find(|c| is(c, NS_DAV, "status"))
                .and_then(|c| parse_status_line(&text_of(&c)));
            let mut props = Props::default();
            for ps in n.children().filter(|c| is(c, NS_DAV, "propstat")) {
                let st = ps
                    .children()
                    .find(|c| is(c, NS_DAV, "status"))
                    .and_then(|c| parse_status_line(&text_of(&c)))
                    .unwrap_or(200);
                if !(200..300).contains(&st) {
                    continue;
                }
                for p in ps.children().filter(|c| is(c, NS_DAV, "prop")) {
                    read_prop(&p, &mut props);
                }
            }
            for href in hrefs {
                ms.responses.push(Response {
                    href,
                    status,
                    props: props.clone(),
                });
            }
        }
    }
    Ok(ms)
}

/// Does an error body carry `<DAV:valid-sync-token/>` (the token is stale)?
pub fn is_invalid_sync_token(body: &str) -> bool {
    match Document::parse(body.trim()) {
        Ok(d) => d.descendants().any(|n| is(&n, NS_DAV, "valid-sync-token")),
        Err(_) => body.contains("valid-sync-token"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping_in_bodies() {
        let b = multiget(&["/c/a&b<1>.ics".to_string()]);
        assert!(b.contains("/c/a&amp;b&lt;1&gt;.ics"));
        assert!(Document::parse(&b).is_ok());
        assert!(Document::parse(&calendar_query(0, 86400)).is_ok());
        assert!(sync_collection(Some("a\"<b")).contains("a&quot;&lt;b"));
        for b in [
            propfind_etag(),
            propfind_discover(),
            propfind_home_set(),
            propfind_calendars(),
            propfind_state(),
            sync_collection(None),
        ] {
            assert!(Document::parse(&b).is_ok());
        }
    }

    #[test]
    fn prefixes_and_default_namespace() {
        let a = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
<d:response><d:href>/cal/x.ics</d:href><d:propstat><d:prop><d:getetag>"e1"</d:getetag>
<c:calendar-data>BEGIN:VCALENDAR
END:VCALENDAR</c:calendar-data></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let b = r#"<multistatus xmlns="DAV:"><response><href>http://h/cal/x.ics</href><propstat><prop><getetag>"e1"</getetag></prop>
<status>HTTP/1.1 200 OK</status></propstat></response><sync-token>tok</sync-token></multistatus>"#;
        let ma = parse_multistatus(a).unwrap();
        let mb = parse_multistatus(b).unwrap();
        assert_eq!(ma.responses[0].props.etag.as_deref(), Some("\"e1\""));
        assert!(ma.responses[0]
            .props
            .calendar_data
            .as_deref()
            .unwrap()
            .contains("VCALENDAR"));
        assert_eq!(mb.responses[0].props.etag.as_deref(), Some("\"e1\""));
        assert_eq!(mb.sync_token.as_deref(), Some("tok"));
    }

    #[test]
    fn calendar_listing_and_missing_props() {
        let x = r#"<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:A="http://apple.com/ns/ical/" xmlns:CS="http://calendarserver.org/ns/">
<D:response><D:href>/home/work/</D:href>
<D:propstat><D:prop><D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Work &amp; Co</D:displayname>
<A:calendar-color>#FF0000FF</A:calendar-color><CS:getctag>c1</CS:getctag>
<C:supported-calendar-component-set><C:comp name="VEVENT"/><C:comp name="vtodo"/></C:supported-calendar-component-set>
<D:current-user-privilege-set><D:privilege><D:read/></D:privilege><D:privilege><D:write-content/></D:privilege></D:current-user-privilege-set>
</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
<D:propstat><D:prop><D:sync-token/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response></D:multistatus>"#;
        let r = &parse_multistatus(x).unwrap().responses[0];
        assert!(r.props.is_calendar && r.props.is_collection);
        assert_eq!(r.props.displayname.as_deref(), Some("Work & Co"));
        assert_eq!(r.props.color.as_deref(), Some("#FF0000FF"));
        assert_eq!(
            r.props.components.as_deref(),
            Some(&["VEVENT".to_string(), "VTODO".to_string()][..])
        );
        assert_eq!(
            r.props.privileges.as_ref().unwrap(),
            &["read", "write-content"]
        );
        assert_eq!(r.props.sync_token, None);
    }

    #[test]
    fn principal_and_deleted() {
        let x = r#"<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:response><D:href>/</D:href><D:propstat><D:prop>
<D:current-user-principal><D:href>/p/me/</D:href></D:current-user-principal>
<C:calendar-home-set><D:href>/cal/me/</D:href></C:calendar-home-set></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response><D:href>/cal/me/gone.ics</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response></D:multistatus>"#;
        let m = parse_multistatus(x).unwrap();
        assert_eq!(m.responses[0].props.principal.as_deref(), Some("/p/me/"));
        assert_eq!(m.responses[0].props.home_set.as_deref(), Some("/cal/me/"));
        assert_eq!(m.responses[1].status, Some(404));
        assert!(parse_multistatus("<html/>").is_err());
        assert!(parse_multistatus("garbage").is_err());
    }

    #[test]
    fn sync_token_error() {
        assert!(is_invalid_sync_token(
            "<D:error xmlns:D=\"DAV:\"><D:valid-sync-token/></D:error>"
        ));
        assert!(!is_invalid_sync_token(
            "<D:error xmlns:D=\"DAV:\"><D:other/></D:error>"
        ));
    }
}
