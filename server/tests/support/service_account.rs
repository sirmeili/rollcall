//! A made-up Firebase project: its settings, and the service-account key that the server signs
//! its requests for access tokens with. The key is made when a test runs, never stored.

use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use rsa::signature::Verifier;
use rsa::{Generate, PrivateKey};
use serde_json::{Value, json};
use sha2::Sha256;

use super::jwt::Jwt;

pub const PROJECT: &str = "rollcall-test";
pub const EMAIL: &str = "firebase-adminsdk-abc12@rollcall-test.iam.gserviceaccount.com";

pub struct ServiceAccount {
    /// The file that Firebase's console downloads.
    pub file: String,
    pub private_key: String,
    key: PrivateKey,
}

impl ServiceAccount {
    pub fn new() -> Self {
        let key = PrivateKey::generate();
        let private_key = key.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        let file = json!({
            "type": "service_account",
            "project_id": PROJECT,
            "private_key_id": "0123456789abcdef0123456789abcdef01234567",
            "private_key": private_key,
            "client_email": EMAIL,
            "client_id": "123456789012345678901",
            "auth_uri": "https://accounts.google.com/o/oauth2/auth",
            "token_uri": "https://oauth2.googleapis.com/token",
        });
        Self {
            file: file.to_string(),
            private_key,
            key,
        }
    }

    /// The settings that set Firebase up on a server.
    pub fn settings(&self) -> Vec<(&str, &str)> {
        vec![
            ("FIREBASE_PROJECT_ID", PROJECT),
            ("FIREBASE_APP_ID", "1:123456789012:android:0123456789abcdef"),
            // In two parts, so that nothing takes it for a real key.
            (
                "FIREBASE_API_KEY",
                concat!("AIza", "Sy0123456789abcdefghijklmnopqrstu"),
            ),
            ("FIREBASE_SENDER_ID", "123456789012"),
            ("FIREBASE_SERVICE_ACCOUNT", &self.file),
        ]
    }

    /// The claims of an assertion (RFC 7523), once its signature is checked with this key.
    pub fn claims(&self, assertion: &str) -> Value {
        let token = Jwt::read(assertion);
        let signature = Signature::try_from(token.signature.as_slice()).unwrap();
        VerifyingKey::<Sha256>::new(self.key.to_public_key())
            .verify(token.signed.as_bytes(), &signature)
            .expect("the assertion's signature is wrong");
        assert_eq!(token.header, json!({"alg": "RS256", "typ": "JWT"}));
        token.claims
    }
}
