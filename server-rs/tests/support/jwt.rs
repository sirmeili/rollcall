//! Reading a signed token (a JWT): three parts in base64, the header, the claims and the
//! signature over the first two.

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde_json::Value;

pub struct Jwt<'a> {
    pub header: Value,
    pub claims: Value,
    /// The text that was signed.
    pub signed: &'a str,
    pub signature: Vec<u8>,
}

impl<'a> Jwt<'a> {
    /// Its parts. The caller checks the signature.
    pub fn read(token: &'a str) -> Self {
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let (header, claims) = signed.split_once('.').unwrap();
        Self {
            header: serde_json::from_slice(&unbase64(header)).unwrap(),
            claims: serde_json::from_slice(&unbase64(claims)).unwrap(),
            signed,
            signature: unbase64(signature),
        }
    }
}

pub fn base64(bytes: &[u8]) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

pub fn unbase64(text: &str) -> Vec<u8> {
    BASE64_URL_SAFE_NO_PAD.decode(text).unwrap()
}
