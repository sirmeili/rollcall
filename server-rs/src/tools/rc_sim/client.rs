//! Sending a scan to the server, as a scanner does.

use std::error::Error;
use std::io;
use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use serde::Serialize;
use serde_json::Value;

use crate::python::os_error;
use crate::random;
use crate::tools::dumps::Dump;

const FW_VERSION: &str = "simulator";
const PATIENCE: Duration = Duration::from_secs(10);

/// What a scanner sends.
#[derive(Serialize)]
pub struct Scan<'a> {
    pub event_id: String,
    pub device_id: &'a str,
    pub action: &'a str,
    pub tag_uid: &'a str,
    pub blocks: &'a [String],
    pub read_ok: bool,
    pub fw_version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scanned_at: Option<String>,
}

impl<'a> Scan<'a> {
    pub fn new(dump: &'a Dump, action: &'a str, device_id: &'a str) -> Self {
        Self {
            event_id: new_uuid(),
            device_id,
            action,
            tag_uid: &dump.tag_uid,
            blocks: &dump.blocks,
            read_ok: true,
            fw_version: FW_VERSION,
            scanned_at: None,
        }
    }
}

/// The server's answer. `body` is an empty object if a refusal isn't JSON.
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

/// The error says why there is no answer.
pub async fn post(server: &str, token: &str, scan: &Scan<'_>) -> Result<Answer, String> {
    if !server.starts_with("http://") && !server.starts_with("https://") {
        return Err("the server URL must start with http:// or https://".to_owned());
    }
    let url = format!("{}/api/v1/scans", server.trim_end_matches('/'));
    let client = Client::builder().timeout(PATIENCE).redirect(redirects());
    let client = client.build().map_err(|error| reason(&error))?;
    let sending = client.post(url).bearer_auth(token).json(scan).send();
    let answer = sending
        .await
        .map_err(|error| format!("<urlopen error {}>", reason(&error)))?;
    let status = answer.status();
    let text = answer.text().await.map_err(|error| reason(&error))?;
    let body = if text.is_empty() { "{}" } else { &text };
    let body = match serde_json::from_str(body) {
        Ok(body) => body,
        Err(error) if status.is_success() => return Err(error.to_string()),
        Err(_) => Value::Object(serde_json::Map::new()),
    };
    Ok(Answer {
        status: status.as_u16(),
        body,
    })
}

/// These two would send the scan again somewhere else, which Python didn't do.
fn redirects() -> Policy {
    Policy::custom(|attempt| match attempt.status() {
        StatusCode::TEMPORARY_REDIRECT | StatusCode::PERMANENT_REDIRECT => attempt.stop(),
        _ => Policy::default().redirect(attempt),
    })
}

/// What went wrong underneath, without the address.
fn reason(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "timed out".to_owned();
    }
    let mut cause: &dyn Error = error;
    while let Some(deeper) = cause.source() {
        cause = deeper;
        if let Some(error) = cause.downcast_ref::<io::Error>()
            && error.raw_os_error().is_some()
        {
            return os_error(error);
        }
    }
    os_error(&io::Error::other(cause.to_string()))
}

fn new_uuid() -> String {
    let mut bytes: [u8; 16] = random::bytes().expect("the system gives random bytes");
    // The version and the variant of a random UUID.
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    with_dashes(&bytes)
}

/// An event ID in any of the forms that Python's `UUID` reads.
pub fn parse_uuid(text: &str) -> Option<String> {
    let text = text.replace("urn:", "").replace("uuid:", "");
    let hex = text.trim_matches(['{', '}']).replace('-', "");
    let is_uuid = hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    let bytes = crate::decoder::from_hex(&hex).ok().filter(|_| is_uuid)?;
    Some(with_dashes(&bytes))
}

fn with_dashes(bytes: &[u8]) -> String {
    let hex = crate::decoder::to_hex(bytes).to_lowercase();
    let parts = [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ];
    parts.join("-")
}
