//! Users' phones, registered for phone notifications: one with a Web Push endpoint, whose keys
//! open what is sent to it, and one of the google app flavor, with an FCM token.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use hkdf::Hkdf;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use serde_json::{Value, json};
use sha2::Sha256;

use super::callers::{hash, time_from_now};
use super::fake_push::{FakePush, PushMessage};
use super::jwt::{Jwt, base64, unbase64};
use super::server::Server;

pub struct WebPushPhone {
    /// Its device id.
    pub id: String,
    /// The push service's origin, and this phone's path there.
    origin: String,
    path: String,
    key: SecretKey,
    auth: [u8; 16],
}

impl WebPushPhone {
    pub fn new(id: &str, push: &FakePush) -> Self {
        Self {
            id: id.to_owned(),
            origin: push.origin.clone(),
            path: format!("/push/{id}"),
            key: SecretKey::generate(),
            auth: *b"0123456789abcdef",
        }
    }

    pub fn endpoint(&self) -> String {
        format!("{}{}", self.origin, self.path)
    }

    /// What a phone gives the server so that it can encrypt for it: its public key, and a
    /// secret they share.
    pub fn keys(&self) -> (String, String) {
        (base64(&self.public_key()), base64(&self.auth))
    }

    fn public_key(&self) -> Vec<u8> {
        self.key.public_key().to_sec1_point(false).as_bytes().into()
    }

    /// Give it to a user, and register it. This writes to the database: the route that
    /// registers a phone rightly accepts only an https:// endpoint, and the fake has none.
    pub async fn register(&self, server: &Server, username: &str) {
        server.sql(&self.registration(username)).await;
    }

    /// The SQL with which `register` does it.
    pub fn registration(&self, username: &str) -> String {
        let (public_key, auth) = self.keys();
        let (id, endpoint) = (&self.id, self.endpoint());
        format!(
            "{device};
             INSERT INTO push_endpoint
                 (device_id, route, endpoint, p256dh, auth, registered_at, failures)
             VALUES ('{id}', 'web_push', '{endpoint}', '{public_key}', '{auth}', {now}, 0)",
            device = new_device(id, username),
            now = time_from_now("+0 days"),
        )
    }

    /// The payload of a message to this phone (RFC 8291). Only a message encrypted for this
    /// phone can be decrypted.
    pub fn decrypt(&self, message: &PushMessage) -> Value {
        assert_eq!(message.path, self.path);
        assert_eq!(message.header("Content-Encoding"), "aes128gcm");
        // The body: a salt, the size of a record, the sender's public key after its length,
        // and one encrypted record.
        let (salt, rest) = message.body.split_at(16);
        let (_record_size, rest) = rest.split_at(4);
        let (sender, encrypted) = rest[1..].split_at(rest[0].into());

        let sender_key = PublicKey::from_sec1_bytes(sender).unwrap();
        let shared =
            p256::ecdh::diffie_hellman(self.key.to_nonzero_scalar(), sender_key.as_affine());
        let info = [b"WebPush: info\0", self.public_key().as_slice(), sender].concat();
        let secret: [u8; 32] = derive(&self.auth, shared.raw_secret_bytes(), &info);
        let key: [u8; 16] = derive(salt, &secret, b"Content-Encoding: aes128gcm\0");
        let nonce: [u8; 12] = derive(salt, &secret, b"Content-Encoding: nonce\0");

        let mut text = Aes128Gcm::new(&key.into())
            .decrypt(&Nonce::from(nonce), encrypted)
            .expect("the message wasn't encrypted for this phone");
        // The text of the last record ends with a 2, and any number of zeros.
        while text.pop().unwrap() != 2 {}
        serde_json::from_slice(&text).unwrap()
    }

    /// The claims that the server signed a message with (RFC 8292), once the signature is
    /// checked with `public_key`: the one the server tells phones, which the message must name.
    pub fn vapid_claims(&self, message: &PushMessage, public_key: &str) -> Value {
        let header = message.header("Authorization").strip_prefix("vapid ");
        let parts: Vec<&str> = header.unwrap().split(',').map(str::trim).collect();
        let part = |name| {
            parts
                .iter()
                .find_map(|part| part.strip_prefix(name))
                .unwrap()
        };
        assert_eq!(part("k="), public_key);

        let token = Jwt::read(part("t="));
        let key = VerifyingKey::from_sec1_bytes(&unbase64(public_key)).unwrap();
        let signature = Signature::from_slice(&token.signature).unwrap();
        key.verify(token.signed.as_bytes(), &signature)
            .expect("the VAPID signature is wrong");
        assert_eq!(token.header["alg"], "ES256");
        assert_eq!(token.claims["aud"], json!(self.origin));
        token.claims
    }
}

/// HKDF with SHA-256: `SIZE` bytes from a secret, for one purpose.
fn derive<const SIZE: usize>(salt: &[u8], secret: &[u8], purpose: &[u8]) -> [u8; SIZE] {
    let mut bytes = [0; SIZE];
    Hkdf::<Sha256>::new(Some(salt), secret)
        .expand(purpose, &mut bytes)
        .unwrap();
    bytes
}

pub struct FcmPhone {
    /// Its device id.
    pub id: String,
    /// Its FCM registration token.
    pub token: String,
}

impl FcmPhone {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            token: format!("fcm-token_{id}:123-XYZ"),
        }
    }

    /// Give it to a user, and register it.
    pub async fn register(&self, server: &Server, username: &str) {
        server.sql(&self.registration(username)).await;
    }

    /// The SQL with which `register` does it.
    pub fn registration(&self, username: &str) -> String {
        let Self { id, token } = self;
        format!(
            "{device};
             INSERT INTO push_endpoint (device_id, route, endpoint, registered_at, failures)
             VALUES ('{id}', 'fcm', '{token}', {now}, 0)",
            device = new_device(id, username),
            now = time_from_now("+0 days"),
        )
    }
}

fn new_device(id: &str, username: &str) -> String {
    format!(
        "INSERT INTO device (id, name, token_hash, created_at, user_id)
         SELECT '{id}', 'Pixel 9', '{hash}', {now}, id FROM user
         WHERE username = '{username}'",
        hash = hash(id),
        now = time_from_now("+0 days"),
    )
}
