//! Wire types (JSON), field names as in the LocalSend protocol v2.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_version() -> String {
    crate::PROTOCOL_VERSION.to_string()
}

/// Device info as sent by `/register`, multicast and inside `prepare-upload`.
/// `port`, `protocol`, `announce` are absent in some messages (`/info`, `info` of prepare-upload).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub alias: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub device_model: Option<String>,
    #[serde(default)]
    pub device_type: Option<String>,
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default)]
    pub download: bool,
    /// Multicast only: true = announcement (peers should answer), false = reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announce: Option<bool>,
}

impl DeviceInfo {
    /// `https` unless the peer says `http`.
    pub fn is_https(&self) -> bool {
        self.protocol.as_deref() != Some("http")
    }
}

/// One file in a `prepare-upload` request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMeta {
    pub id: String,
    pub file_name: String,
    pub size: u64,
    #[serde(default)]
    pub file_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<FileMetadata>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrepareUploadRequest {
    pub info: DeviceInfo,
    pub files: BTreeMap<String, FileMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareUploadResponse {
    pub session_id: String,
    /// fileId -> upload token.
    pub files: BTreeMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_example() {
        let j = r#"{
          "alias": "Nice Orange",
          "version": "2.0",
          "deviceModel": "Samsung",
          "deviceType": "mobile",
          "fingerprint": "random string",
          "port": 53317,
          "protocol": "https",
          "download": true
        }"#;
        let d: DeviceInfo = serde_json::from_str(j).unwrap();
        assert_eq!(d.alias, "Nice Orange");
        assert_eq!(d.port, Some(53317));
        assert!(d.download && d.is_https());
        assert_eq!(d.announce, None);
        let back: DeviceInfo = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn multicast_announce_and_info_without_port() {
        let j = r#"{"alias":"A","version":"2.0","deviceModel":null,"deviceType":"desktop",
                    "fingerprint":"f","port":1,"protocol":"http","download":false,"announce":true}"#;
        let d: DeviceInfo = serde_json::from_str(j).unwrap();
        assert_eq!(d.announce, Some(true));
        assert!(!d.is_https());
        let j = r#"{"alias":"A","fingerprint":"f"}"#;
        let d: DeviceInfo = serde_json::from_str(j).unwrap();
        assert_eq!(d.version, "2.0");
        assert!(!d.download);
        let s = serde_json::to_string(&d).unwrap();
        assert!(!s.contains("port") && !s.contains("announce"));
    }

    #[test]
    fn prepare_upload_example() {
        let j = r#"{
          "info": {"alias":"Nice Orange","version":"2.0","deviceModel":"Samsung",
                   "deviceType":"mobile","fingerprint":"random string","port":53317,
                   "protocol":"https","download":true},
          "files": {
            "some file id": {
              "id":"some file id","fileName":"my image.jpg","size":324242,
              "fileType":"image/jpeg","sha256":"*sha256 hash*","preview":"*preview data*",
              "metadata":{"modified":"2021-01-01T12:34:56Z","accessed":"2021-01-01T12:34:56Z"}
            }
          }
        }"#;
        let r: PrepareUploadRequest = serde_json::from_str(j).unwrap();
        let f = &r.files["some file id"];
        assert_eq!(f.file_name, "my image.jpg");
        assert_eq!(f.size, 324242);
        assert_eq!(
            f.metadata.as_ref().unwrap().modified.as_deref(),
            Some("2021-01-01T12:34:56Z")
        );
        let resp = r#"{"sessionId":"mySessionId","files":{"someFileId":"someFileToken"}}"#;
        let p: PrepareUploadResponse = serde_json::from_str(resp).unwrap();
        assert_eq!(p.session_id, "mySessionId");
        assert_eq!(p.files["someFileId"], "someFileToken");
        let out = serde_json::to_string(&p).unwrap();
        assert!(out.contains("sessionId"));
    }
}
