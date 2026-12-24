//! A [`Session`] bundles a transport with credentials and the http policy, and
//! offers the WebDAV verbs the sync code needs. Every request goes through
//! [`Session::send`], which enforces the `allow_http` flag and maps 401 to `Auth`.

use super::http::{status_error, Credentials, NetError, Req, Resp, Secret, Transport};
use std::sync::Arc;

#[derive(Clone)]
pub struct Session {
    pub transport: Arc<dyn Transport>,
    pub creds: Credentials,
    pub allow_http: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("user", &self.creds.user)
            .field("allow_http", &self.allow_http)
            .finish()
    }
}

impl Session {
    pub fn new(
        transport: Arc<dyn Transport>,
        user: &str,
        pass: Secret,
        allow_http: bool,
    ) -> Session {
        Session {
            transport,
            creds: Credentials {
                user: user.to_string(),
                pass,
            },
            allow_http,
        }
    }

    /// Send one request. `Err` for transport failures, a refused scheme and 401.
    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Result<Resp, NetError> {
        let lower = url
            .get(..7)
            .map(|s| s.eq_ignore_ascii_case("http://"))
            .unwrap_or(false);
        if lower && !self.allow_http {
            return Err(NetError::InsecureNotAllowed);
        }
        let req = Req {
            method: method.to_string(),
            url: url.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body,
            auth: Some(self.creds.clone()),
        };
        let resp = self.transport.request(&req)?;
        if resp.status == 401 {
            return Err(NetError::Auth);
        }
        Ok(resp)
    }

    /// PROPFIND with a `Depth` header and an XML body.
    pub fn propfind(&self, url: &str, depth: u8, body: &str) -> Result<Resp, NetError> {
        let d = depth.to_string();
        self.send(
            "PROPFIND",
            url,
            &[
                ("Depth", &d),
                ("Content-Type", "application/xml; charset=utf-8"),
            ],
            body.as_bytes().to_vec(),
        )
    }

    /// REPORT (Depth 1 for collection reports).
    pub fn report(&self, url: &str, body: &str) -> Result<Resp, NetError> {
        self.send(
            "REPORT",
            url,
            &[
                ("Depth", "1"),
                ("Content-Type", "application/xml; charset=utf-8"),
            ],
            body.as_bytes().to_vec(),
        )
    }

    /// Require a 2xx answer.
    pub fn ok(resp: Resp) -> Result<Resp, NetError> {
        if resp.is_success() {
            Ok(resp)
        } else {
            Err(status_error(resp.status))
        }
    }
}
