//! An FCM message (Firebase Cloud Messaging, the HTTP v1 API), and the access token that Google
//! gives for what the service account signed (RFC 7523).

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::sync::Mutex;

use super::WEEK_IN_SECONDS;
use super::firebase::ServiceAccount;
use super::transport::{Message, NOT_SENT, Sentence, Transport};

const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
/// Whom the signature is for: always Google, also where a test has it sent elsewhere.
const GOOGLE: &str = "https://oauth2.googleapis.com/token";
const SIGNED_FOR: i64 = 3600;
/// A new access token is asked for this many seconds before the old one ends.
const EARLY: i64 = 300;

/// The access token in use. It is kept until it has nearly ended, or FCM refuses it.
pub struct AccessTokens {
    url: String,
    kept: Mutex<Option<Kept>>,
}

struct Kept {
    /// The service account it is for: its email address and its public key.
    account: (String, Vec<u8>),
    token: String,
    until: i64,
}

impl AccessTokens {
    pub fn new(url: String) -> Self {
        let kept = Mutex::default();
        Self { url, kept }
    }

    pub async fn get(
        &self,
        account: &ServiceAccount,
        transport: &Transport,
        now: OffsetDateTime,
    ) -> Result<String, Sentence> {
        let now = now.unix_timestamp();
        let which = (account.email.clone(), account.key.n().to_vec());
        // Held while asking, so that only one of several messages asks.
        let mut kept = self.kept.lock().await;
        if let Some(kept) = &*kept
            && kept.account == which
            && now < kept.until
        {
            return Ok(kept.token.clone());
        }
        let assertion = assertion(account, now);
        let assertion = assertion.map_err(|_| NOT_SENT)?;
        let new = transport.access_token(&self.url, &assertion).await?;
        *kept = Some(Kept {
            account: which,
            token: new.token.clone(),
            until: now.saturating_add(new.seconds) - EARLY,
        });
        Ok(new.token)
    }

    /// Forget a token that FCM refused, so that the next message asks for a new one.
    pub async fn forget(&self) {
        *self.kept.lock().await = None;
    }
}

/// The signed request for an access token (a JWT).
fn assertion(account: &ServiceAccount, now: i64) -> Result<String, ErrorStack> {
    let claims = json!({
        "iss": account.email,
        "scope": SCOPE,
        "aud": GOOGLE,
        "iat": now,
        "exp": now + SIGNED_FOR,
    });
    let part = |text: &str| BASE64_URL_SAFE_NO_PAD.encode(text);
    let header = r#"{"alg":"RS256","typ":"JWT"}"#;
    let signed = format!("{}.{}", part(header), part(&claims.to_string()));
    let key = PKey::from_rsa(account.key.clone())?;
    let mut signer = Signer::new(MessageDigest::sha256(), &key)?;
    let signature = signer.sign_oneshot_to_vec(signed.as_bytes())?;
    let signature = BASE64_URL_SAFE_NO_PAD.encode(signature);
    Ok(format!("{signed}.{signature}"))
}

/// The message with `payload` for the phone with this registration token. `url` is FCM's
/// address, up to the path.
pub fn fcm_message(
    url: &str,
    project: &str,
    phone: &str,
    payload: &str,
    access_token: &str,
) -> Option<Message> {
    let payload: Value = serde_json::from_str(payload).ok()?;
    // High: each is shown at once, which is what Google wants that priority kept for.
    let android = json!({"priority": "high", "ttl": format!("{WEEK_IN_SECONDS}s")});
    let body = json!({"message": {"token": phone, "data": payload, "android": android}});
    Some(Message {
        address: format!("{url}/v1/projects/{project}/messages:send"),
        headers: vec![
            ("Authorization", format!("Bearer {access_token}")),
            ("Content-Type", "application/json".to_owned()),
        ],
        body: body.to_string().into_bytes(),
    })
}
