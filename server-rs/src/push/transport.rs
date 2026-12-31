//! Handing a message to a push service, and asking Google for an access token.
//!
//! No error or log repeats an address, a key or what the other side said.

use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;

const TIMEOUT: Duration = Duration::from_secs(15);
const JWT_BEARER: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";

/// A message as a push service takes it. The headers and the address are secret, so it has no
/// `Debug`.
pub struct Message {
    pub address: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

/// A token for FCM, and for how many seconds it counts. No `Debug` either.
#[derive(Deserialize)]
pub struct AccessToken {
    #[serde(rename = "access_token")]
    pub token: String,
    #[serde(rename = "expires_in")]
    pub seconds: i64,
}

/// What went wrong, as a sentence that anyone may see.
pub type Sentence = &'static str;

pub const NOT_SENT: Sentence = "The phone notification couldn't be sent.";
const REFUSED: Sentence = "Google refused the Firebase service-account key.";
const NO_SIGN_IN: Sentence = "Google's sign-in for Firebase couldn't be reached.";

pub struct Transport(Client);

impl Transport {
    pub fn new() -> Result<Self, String> {
        let client = Client::builder()
            .timeout(TIMEOUT)
            // A message goes only to the address that the phone gave, and what is signed for
            // Google only to Google.
            .redirect(Policy::none())
            // Messages are too rare to keep a connection open for the next.
            .pool_max_idle_per_host(0)
            .build();
        client
            .map(Self)
            .map_err(|error| format!("the push services: {error}"))
    }

    /// Post a message. Gives the status that the push service answers.
    pub async fn post(&self, message: Message) -> Result<StatusCode, Sentence> {
        // A phone can register an address that isn't one.
        let address = Url::parse(&message.address).map_err(|_| NOT_SENT)?;
        let mut request = self.0.post(address);
        for (name, value) in message.headers {
            request = request.header(name, value);
        }
        let answer = request.body(message.body).send().await;
        answer.map(|answer| answer.status()).map_err(|error| {
            if error.is_timeout() {
                "The push service didn't answer in time."
            } else {
                "The push service couldn't be reached."
            }
        })
    }

    /// Exchange what the service account signed for an access token (RFC 7523).
    pub async fn access_token(&self, url: &str, assertion: &str) -> Result<AccessToken, Sentence> {
        let form = form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", JWT_BEARER)
            .append_pair("assertion", assertion)
            .finish();
        let request = self
            .0
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form);
        let answer = request.send().await.map_err(|_| NO_SIGN_IN)?;
        match answer.status().as_u16() {
            200 => {}
            400 | 401 | 403 => return Err(REFUSED),
            _ => return Err(NO_SIGN_IN),
        }
        let token: AccessToken = answer.json().await.map_err(|_| NO_SIGN_IN)?;
        if token.token.is_empty() {
            return Err(NO_SIGN_IN);
        }
        Ok(token)
    }
}
