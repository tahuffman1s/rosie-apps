//! Account discovery (RFC 6764 well-known URIs + RFC 4791 principal/home-set).
//!
//! Input is a server URL or an e-mail address:
//! - e-mail: iCloud, Fastmail and Google are recognised by domain; everything else
//!   uses `https://<domain>/.well-known/caldav`;
//! - URL: the URL itself is tried first, then `<origin>/.well-known/caldav`.
//!
//! Not implemented: DNS SRV/TXT lookup (`_caldavs._tcp`), because the standard library
//! has no SRV resolver. Servers that only advertise themselves through SRV need their
//! URL typed in. Credentials follow a redirect only to the same origin or to an
//! https host of the same registrable domain (`example.com` to `caldav.example.com`,
//! see `http::auth_allowed`); a redirect to an unrelated host ends in `Auth` and the
//! user must enter the final address.
//!
//! From the first reachable resource we follow `current-user-principal` to
//! `calendar-home-set` and list the calendars (Depth 1). A URL that already is a
//! calendar collection, or the home set itself, also works.

use super::accounts::{new_account_id, Account, CalendarCfg};
use super::http::NetError;
use super::session::Session;
use super::util::{canon_href, href_key, resolve};
use super::xml;
use std::collections::BTreeMap;
use url::Url;

/// A calendar found on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteCalendar {
    /// Canonical path.
    pub href: String,
    /// Absolute URL.
    pub url: String,
    pub displayname: String,
    pub color: Option<String>,
    pub ctag: Option<String>,
    /// Current sync-token; `Some` means the collection supports sync-collection.
    pub sync_token: Option<String>,
    pub writable: bool,
}

impl RemoteCalendar {
    pub fn supports_sync_token(&self) -> bool {
        self.sync_token.is_some()
    }
    pub fn to_cfg(&self) -> CalendarCfg {
        CalendarCfg {
            href: self.href.clone(),
            url: self.url.clone(),
            displayname: self.displayname.clone(),
            color: self.color.clone(),
            writable: self.writable,
            visible: true,
            ctag: None,
            sync_token: None,
            last_sync: 0,
            last_error: None,
        }
    }
}

/// Test hooks.
#[derive(Clone, Debug, Default)]
pub struct DiscoverOptions {
    /// Domain (lower case) to start URL, replacing the built-in provider table and the
    /// well-known default. Lets tests map an e-mail domain to a local fake server.
    pub domain_overrides: BTreeMap<String, String>,
}

const ICLOUD: &[&str] = &["icloud.com", "me.com", "mac.com"];
const FASTMAIL: &[&str] = &["fastmail.com", "fastmail.fm", "messagingengine.com"];
const GOOGLE_MAIL: &[&str] = &["gmail.com", "googlemail.com", "google.com"];
const GOOGLE_HOSTS: &[&str] = &["google.com", "googleapis.com", "googleusercontent.com"];

fn host_in(host: &str, list: &[&str]) -> bool {
    let h = host.to_ascii_lowercase();
    list.iter()
        .any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

/// Remove `user:pass@` from a URL typed by the user. Returns the cleaned input and
/// the user name found there (the password is dropped; it belongs in the password field).
pub fn sanitize_input(input: &str) -> (String, Option<String>) {
    let t = input.trim();
    if let Some(i) = t.find("://") {
        let (scheme, rest) = t.split_at(i + 3);
        let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if let Some(at) = rest[..auth_end].rfind('@') {
            let userinfo = &rest[..at];
            let user = userinfo.split(':').next().unwrap_or("");
            let user = super::util::pct_decode(user);
            let cleaned = format!("{scheme}{}", &rest[at + 1..]);
            return (cleaned, Some(user).filter(|u| !u.is_empty()));
        }
    }
    (t.to_string(), None)
}

/// The list of URLs to probe for `input`.
pub fn start_urls(input: &str, opts: &DiscoverOptions) -> Result<Vec<String>, NetError> {
    let (clean, _) = sanitize_input(input);
    if clean.is_empty() {
        return Err(NetError::BadInput(
            "Enter a server address or e-mail.".into(),
        ));
    }
    if !clean.contains("://") && clean.contains('@') && !clean.contains('/') {
        let domain = clean
            .rsplit('@')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if domain.is_empty() || !domain.contains('.') {
            return Err(NetError::BadInput(
                "That e-mail address looks wrong.".into(),
            ));
        }
        if let Some(u) = opts.domain_overrides.get(&domain) {
            return Ok(vec![u.clone()]);
        }
        if GOOGLE_MAIL.contains(&domain.as_str()) {
            return Err(NetError::GoogleUnsupported);
        }
        if ICLOUD.contains(&domain.as_str()) {
            return Ok(vec!["https://caldav.icloud.com/".into()]);
        }
        if FASTMAIL.contains(&domain.as_str()) {
            return Ok(vec!["https://caldav.fastmail.com/".into()]);
        }
        return Ok(vec![format!("https://{domain}/.well-known/caldav")]);
    }
    let with_scheme = if clean.contains("://") {
        clean
    } else {
        format!("https://{clean}")
    };
    let url = Url::parse(&with_scheme)
        .map_err(|_| NetError::BadInput("That server address looks wrong.".into()))?;
    let host = url
        .host_str()
        .ok_or_else(|| NetError::BadInput("That server address looks wrong.".into()))?;
    if host_in(host, GOOGLE_HOSTS) {
        return Err(NetError::GoogleUnsupported);
    }
    let mut v = vec![url.to_string()];
    if url.path().trim_end_matches('/') != "/.well-known/caldav" {
        if let Ok(w) = url.join("/.well-known/caldav") {
            v.push(w.to_string());
        }
    }
    Ok(v)
}

fn is_calendar_with_events(p: &xml::Props) -> bool {
    p.is_calendar
        && p.components
            .as_ref()
            .map(|c| c.iter().any(|x| x == "VEVENT"))
            .unwrap_or(true)
}

fn writable(p: &xml::Props) -> bool {
    match &p.privileges {
        None => true,
        Some(v) => v
            .iter()
            .any(|x| matches!(x.as_str(), "write" | "write-content" | "all")),
    }
}

fn to_remote(base: &str, r: &xml::Response) -> Option<RemoteCalendar> {
    let url = resolve(base, &r.href)?;
    let href = canon_href(base, &r.href);
    let name = r
        .props
        .displayname
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            href.trim_end_matches('/')
                .rsplit('/')
                .next()
                .map(super::util::pct_decode)
                .unwrap_or_default()
        });
    Some(RemoteCalendar {
        href,
        url: url.to_string(),
        displayname: name,
        color: r.props.color.clone(),
        ctag: r.props.ctag.clone(),
        sync_token: r.props.sync_token.clone(),
        writable: writable(&r.props),
    })
}

fn multistatus(resp: super::http::Resp) -> Result<xml::Multistatus, NetError> {
    match resp.status {
        207 => xml::parse_multistatus(&resp.text()),
        404 | 410 => Err(NetError::NotFound),
        403 => Err(NetError::Forbidden),
        405 | 501 => Err(NetError::NotCalDav),
        s if (200..300).contains(&s) => Err(NetError::NotCalDav),
        s => Err(super::http::status_error(s)),
    }
}

/// List the VEVENT calendars below a home set (Depth 1).
pub fn list_calendars(s: &Session, home_url: &str) -> Result<Vec<RemoteCalendar>, NetError> {
    let resp = s.propfind(home_url, 1, &xml::propfind_calendars())?;
    let base = if resp.url.is_empty() {
        home_url.to_string()
    } else {
        resp.url.clone()
    };
    let ms = multistatus(resp)?;
    let home_key = href_key(&base, &base);
    let mut out = vec![];
    for r in &ms.responses {
        if !is_calendar_with_events(&r.props) || href_key(&base, &r.href) == home_key {
            continue;
        }
        if let Some(c) = to_remote(&base, r) {
            out.push(c);
        }
    }
    Ok(out)
}

struct Probe {
    url: String,
    props: xml::Props,
}

fn probe(s: &Session, url: &str) -> Result<Probe, NetError> {
    let resp = s.propfind(url, 0, &xml::propfind_discover())?;
    let final_url = if resp.url.is_empty() {
        url.to_string()
    } else {
        resp.url.clone()
    };
    let ms = multistatus(resp)?;
    let first = ms.responses.into_iter().next().ok_or(NetError::NotCalDav)?;
    Ok(Probe {
        url: final_url,
        props: first.props,
    })
}

/// Discover the account behind `input`. The session carries user name and password.
pub fn discover(
    s: &Session,
    input: &str,
    opts: &DiscoverOptions,
) -> Result<(Account, Vec<RemoteCalendar>), NetError> {
    let starts = start_urls(input, opts)?;
    let mut err: Option<NetError> = None;
    let mut found = None;
    for u in &starts {
        match probe(s, u) {
            Ok(p) => {
                found = Some(p);
                break;
            }
            Err(NetError::Auth) => return Err(NetError::Auth),
            Err(e) => {
                if err.is_none() || e == NetError::NotCalDav {
                    err = Some(e);
                }
            }
        }
    }
    let p = found.ok_or_else(|| err.unwrap_or(NetError::NotFound))?;

    let mut principal_url = String::new();
    let (home_url, calendars) = if p.props.is_calendar {
        let resp = s.propfind(&p.url, 0, &xml::propfind_calendars())?;
        let base = if resp.url.is_empty() {
            p.url.clone()
        } else {
            resp.url.clone()
        };
        let ms = multistatus(resp)?;
        let r = ms.responses.first().ok_or(NetError::NotCalDav)?;
        let cal = to_remote(&base, r).ok_or(NetError::NotCalDav)?;
        let up = if base.ends_with('/') { "../" } else { "./" };
        let home = resolve(&base, up)
            .map(|u| u.to_string())
            .unwrap_or_else(|| p.url.clone());
        (home, vec![cal])
    } else {
        let home = if let Some(h) = &p.props.home_set {
            if let Some(pr) = &p.props.principal {
                principal_url = resolve(&p.url, pr)
                    .map(|u| u.to_string())
                    .unwrap_or_default();
            }
            resolve(&p.url, h).map(|u| u.to_string())
        } else if let Some(pr) = &p.props.principal {
            let pu = resolve(&p.url, pr).ok_or(NetError::NotCalDav)?.to_string();
            principal_url = pu.clone();
            let resp = s.propfind(&pu, 0, &xml::propfind_home_set())?;
            let base = if resp.url.is_empty() {
                pu.clone()
            } else {
                resp.url.clone()
            };
            let ms = multistatus(resp)?;
            let h = ms
                .responses
                .iter()
                .find_map(|r| r.props.home_set.clone())
                .ok_or(NetError::NotCalDav)?;
            resolve(&base, &h).map(|u| u.to_string())
        } else {
            // Maybe the URL is the home set itself.
            Some(p.url.clone())
        };
        let home = home.ok_or(NetError::NotCalDav)?;
        let cals = list_calendars(s, &home)?;
        if cals.is_empty() && p.props.home_set.is_none() && p.props.principal.is_none() {
            return Err(NetError::NotCalDav);
        }
        (home, cals)
    };

    let host = Url::parse(&home_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    let (clean, _) = sanitize_input(input);
    let label = if clean.contains('@') && !clean.contains("://") {
        clean.clone()
    } else {
        host
    };
    let acc = Account {
        id: new_account_id(&format!("{}{}", home_url, s.creds.user)),
        label,
        server_url: starts.first().cloned().unwrap_or_default(),
        principal_url,
        home_url,
        username: s.creds.user.clone(),
        allow_http: s.allow_http,
        calendars: calendars.iter().map(RemoteCalendar::to_cfg).collect(),
        last_list: super::util::now_unix(),
    };
    Ok((acc, calendars))
}

/// Discovery without saving anything: "does this work?".
pub fn test_connection(
    s: &Session,
    input: &str,
    opts: &DiscoverOptions,
) -> Result<Vec<RemoteCalendar>, NetError> {
    discover(s, input, opts).map(|(_, c)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs() {
        let o = DiscoverOptions::default();
        assert_eq!(
            start_urls("me@icloud.com", &o).unwrap(),
            vec!["https://caldav.icloud.com/"]
        );
        assert_eq!(
            start_urls("x@fastmail.fm", &o).unwrap(),
            vec!["https://caldav.fastmail.com/"]
        );
        assert_eq!(
            start_urls("a@Example.org", &o).unwrap(),
            vec!["https://example.org/.well-known/caldav"]
        );
        assert_eq!(
            start_urls("a@gmail.com", &o),
            Err(NetError::GoogleUnsupported)
        );
        assert_eq!(
            start_urls("https://apidata.googleusercontent.com/caldav/v2/x", &o),
            Err(NetError::GoogleUnsupported)
        );
        assert_eq!(
            start_urls("https://cal.example.org/dav/", &o).unwrap(),
            vec![
                "https://cal.example.org/dav/",
                "https://cal.example.org/.well-known/caldav"
            ]
        );
        assert_eq!(
            start_urls("cal.example.org", &o).unwrap()[0],
            "https://cal.example.org/"
        );
        assert!(matches!(start_urls("  ", &o), Err(NetError::BadInput(_))));
    }

    #[test]
    fn userinfo_is_stripped() {
        let (c, u) = sanitize_input("https://bob:pw@cal.example.org/dav/");
        assert_eq!(c, "https://cal.example.org/dav/");
        assert_eq!(u.as_deref(), Some("bob"));
        assert!(!format!(
            "{:?}",
            start_urls("https://bob:pw@h.org/", &DiscoverOptions::default())
        )
        .contains("bob"));
        assert_eq!(
            sanitize_input("me@icloud.com"),
            ("me@icloud.com".to_string(), None)
        );
    }
}
