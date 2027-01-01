//! A Web Push message (RFC 8030): encrypted for one phone (RFC 8291), so that the push service
//! can't read it, and signed with the server's VAPID key (RFC 8292).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use openssl::bn::BigNumContext;
use openssl::derive::Deriver;
use openssl::ec::{EcKey, EcPoint};
use openssl::ecdsa::EcdsaSig;
use openssl::error::ErrorStack;
use openssl::pkey::{PKey, Private};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use super::WEEK_IN_SECONDS;
use super::base64url::read_base64url;
use super::keys::{VapidKeys, curve, new_key, public_bytes};
use super::transport::Message;
use crate::random;

/// How long the signature counts. RFC 8292 allows a day.
const SIGNED_FOR: i64 = 12 * 3600;
/// Whom a push service could write to. It names no server or person.
const CONTACT: &str = "mailto:rollcall@localhost";
/// The size of an encrypted record. A payload is always shorter (payload.rs), so there is one.
const RECORD: u32 = 4096;
/// The byte after the text of the last record.
const END: u8 = 2;

/// Where a phone gets its messages, and the keys it made for them, both in base64.
pub struct Subscription {
    pub endpoint: String,
    pub public_key: String,
    pub auth: String,
}

/// The message with `payload` for one phone. None if the phone's keys are no keys.
pub fn web_push(
    to: Subscription,
    payload: &str,
    keys: &VapidKeys,
    now: OffsetDateTime,
) -> Option<Message> {
    let body = encrypt(
        payload.as_bytes(),
        &read_base64url(&to.public_key)?,
        &read_base64url(&to.auth)?,
    )?;
    let signature = sign(&origin(&to.endpoint), keys, now).ok()?;
    Some(Message {
        address: to.endpoint,
        headers: vec![
            ("Authorization", signature),
            ("Content-Encoding", "aes128gcm".to_owned()),
            ("Content-Type", "application/octet-stream".to_owned()),
            ("TTL", WEEK_IN_SECONDS.to_string()),
            ("Urgency", "normal".to_owned()),
        ],
        body,
    })
}

/// A salt, the size of a record, this message's own public key after its length, and the
/// encrypted payload.
fn encrypt(payload: &[u8], phone: &[u8], auth: &[u8]) -> Option<Vec<u8>> {
    let own = new_key().ok()?;
    let own_public = public_bytes(&own).ok()?;
    let shared = shared_secret(own, phone).ok()?;
    let salt = random::bytes::<16>().ok()?;

    let info = [b"WebPush: info\0", phone, &own_public].concat();
    let secret: [u8; 32] = derive(auth, &shared, &info)?;
    let key: [u8; 16] = derive(&salt, &secret, b"Content-Encoding: aes128gcm\0")?;
    let nonce: [u8; 12] = derive(&salt, &secret, b"Content-Encoding: nonce\0")?;
    let text = [payload, &[END]].concat();
    let encrypted = Aes128Gcm::new(&key.into()).encrypt(&Nonce::from(nonce), text.as_slice());

    let size = u8::try_from(own_public.len()).ok()?;
    let start = [&salt, RECORD.to_be_bytes().as_slice(), &[size], &own_public].concat();
    Some([start, encrypted.ok()?].concat())
}

/// What only this message's key and the phone's give together (ECDH).
fn shared_secret(own: EcKey<Private>, phone: &[u8]) -> Result<Vec<u8>, ErrorStack> {
    let (curve, mut context) = (curve()?, BigNumContext::new()?);
    let phone = EcPoint::from_bytes(&curve, phone, &mut context)?;
    let phone = PKey::from_ec_key(EcKey::from_public_key(&curve, &phone)?)?;
    let own = PKey::from_ec_key(own)?;
    let mut both = Deriver::new(&own)?;
    both.set_peer(&phone)?;
    both.derive_to_vec()
}

/// HKDF with SHA-256: `SIZE` bytes from a secret, for one purpose.
fn derive<const SIZE: usize>(salt: &[u8], secret: &[u8], purpose: &[u8]) -> Option<[u8; SIZE]> {
    let mut bytes = [0; SIZE];
    let secret = Hkdf::<Sha256>::new(Some(salt), secret);
    secret.expand(purpose, &mut bytes).ok()?;
    Some(bytes)
}

/// The `Authorization` header: a signed token (a JWT) for this push service, and the key that
/// signed it.
fn sign(origin: &str, keys: &VapidKeys, now: OffsetDateTime) -> Result<String, ErrorStack> {
    let header = r#"{"typ":"JWT","alg":"ES256"}"#;
    let claims = serde_json::json!({
        "aud": origin,
        "exp": now.unix_timestamp() + SIGNED_FOR,
        "sub": CONTACT,
    });
    let part = |text: &str| BASE64_URL_SAFE_NO_PAD.encode(text);
    let signed = format!("{}.{}", part(header), part(&claims.to_string()));
    let signature = EcdsaSig::sign(&Sha256::digest(&signed), &keys.private)?;
    let numbers = [signature.r(), signature.s()];
    let [r, s] = numbers.map(|number| number.to_vec_padded(32));
    let signature = BASE64_URL_SAFE_NO_PAD.encode([r?, s?].concat());
    Ok(format!("vapid t={signed}.{signature},k={}", keys.public))
}

/// The scheme, host and port of a push service's address.
fn origin(endpoint: &str) -> String {
    let (scheme, rest) = endpoint.split_once("://").unwrap_or_default();
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{}://{host}", scheme.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_is_for_the_push_service_only() {
        for (endpoint, expected) in [
            (
                "https://push.example.com/up/abc",
                "https://push.example.com",
            ),
            (
                "https://push.example.com:8443?up",
                "https://push.example.com:8443",
            ),
            ("https://[::1]:80#/a", "https://[::1]:80"),
            ("HTTPS://a", "https://a"),
        ] {
            assert_eq!(origin(endpoint), expected);
        }
    }
}
