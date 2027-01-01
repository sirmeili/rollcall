//! What a phone registers with: where it is reached, and for Web Push also the keys it made for
//! what is sent to it.

use super::base64url::read_base64url;
use crate::answers::Failure;
use crate::fields::{Fields, Mistake, any_text, text};
use crate::json::Json;
use crate::values::not_like;

const LONGEST_ENDPOINT: usize = 2048;
const LONGEST_FCM_TOKEN: usize = 4096;
/// In base64.
const LONGEST_KEY: usize = 128;
const LONGEST_AUTH: usize = 64;
/// A point of the P-256 curve, uncompressed, which the first byte says.
const KEY_SIZE: usize = 65;
const UNCOMPRESSED: u8 = 4;
const AUTH_SIZE: usize = 16;

const WEB_PUSH: &str = "web_push";
const FCM: &str = "fcm";

pub struct Registration {
    pub route: &'static str,
    /// A push service's address for the phone, or its FCM token.
    pub endpoint: String,
    /// Only for Web Push, as is `auth`.
    pub public_key: Option<String>,
    pub auth: Option<String>,
}

pub fn read_registration(mut fields: Fields) -> Result<Registration, Failure> {
    let expected = "<PushRoute.WEB_PUSH: 'web_push'>, <PushRoute.FCM: 'fcm'>";
    let route = fields.form("route", &[WEB_PUSH, FCM], expected);
    if route == Some(FCM) {
        let token = fields.required("endpoint", fcm_token);
        return fields.finish(|| {
            Some(Registration {
                route: FCM,
                endpoint: token?,
                public_key: None,
                auth: None,
            })
        });
    }
    let endpoint = fields.required("endpoint", https_address);
    let public_key = fields.required("p256dh", base64(KEY_SIZE, LONGEST_KEY, Some(UNCOMPRESSED)));
    let auth = fields.required("auth", base64(AUTH_SIZE, LONGEST_AUTH, None));
    fields.finish(|| {
        Some(Registration {
            route: route?,
            endpoint: endpoint?,
            public_key: Some(public_key?),
            auth: Some(auth?),
        })
    })
}

fn wrong(why: String) -> Mistake {
    ("value_error", format!("Value error, {why}"))
}

/// The phone's user chooses the push service, so nothing more is asked of the address.
fn https_address(value: Json) -> Result<String, Mistake> {
    let address = text(0, LONGEST_ENDPOINT)(value)?;
    match address.strip_prefix("https://") {
        Some(rest) if !rest.is_empty() => Ok(address),
        _ => Err(wrong("must be an https:// URL".to_owned())),
    }
}

/// So many bytes, in base64 of at most so many characters. `first` is what the first byte must be.
fn base64(
    size: usize,
    longest: usize,
    first: Option<u8>,
) -> impl FnOnce(Json) -> Result<String, Mistake> {
    move |value| {
        let text = text(0, longest)(value)?;
        let bytes = read_base64url(&text).ok_or(wrong("must be base64url".to_owned()))?;
        if bytes.len() != size || first.is_some_and(|first| bytes[0] != first) {
            return Err(wrong(format!("must be {size} bytes")));
        }
        Ok(text)
    }
}

fn fcm_token(value: Json) -> Result<String, Mistake> {
    let token = any_text(value)?;
    let allowed = |c: u8| c.is_ascii_alphanumeric() || b"_:-".contains(&c);
    if (1..=LONGEST_FCM_TOKEN).contains(&token.len()) && token.bytes().all(allowed) {
        return Ok(token);
    }
    Err(not_like("^[A-Za-z0-9_:-]{1,4096}$"))
}
