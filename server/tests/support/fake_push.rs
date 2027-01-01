//! The push services on this machine: Web Push endpoints, FCM and Google's OAuth token
//! endpoint. It records each message, and can be told to refuse one or not to answer.
//!
//! ```ignore
//! let push = FakePush::start();
//! let server = Server::start_with(&push.settings());
//! let phone = WebPushPhone::new("pixel", &push);
//! phone.register(&server, "viewer").await;
//! // ... something that notifies the user ...
//! let [message] = push.wait_for().await;
//! assert_eq!(phone.decrypt(&message)["kind"], "test");
//! ```
//!
//! The phones are in `phones.rs`, and the key FCM is used with in `service_account.rs`.
//! It runs on its own thread, so it also answers while a test waits without `await`.

use std::collections::VecDeque;
use std::future::pending;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::json;
use tokio::runtime;

use super::waiting::wait_until;

const JWT_BEARER: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";

/// What a push service says as it refuses. The server must never repeat it.
pub const REFUSAL: &str = "the push service's own words";

/// A Web Push or FCM message that a push service accepted.
#[derive(Clone, Debug)]
pub struct PushMessage {
    /// The path it was posted to, which tells whose it is.
    pub path: String,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl PushMessage {
    pub fn header(&self, name: &str) -> &str {
        self.headers[name].to_str().unwrap()
    }
}

/// What a push service does with a message.
#[derive(Clone, Copy, Debug)]
pub enum Reply {
    Status(u16),
    /// The connection stays open, with no answer.
    Silence,
}

#[derive(Default)]
struct Recorded {
    messages: Vec<PushMessage>,
    attempts: usize,
    replies: VecDeque<Reply>,
    assertions: Vec<String>,
    token_requests: usize,
    token_status: Option<StatusCode>,
}

type Shared = Arc<Mutex<Recorded>>;

pub struct FakePush {
    /// Its scheme, host and port.
    pub origin: String,
    token_url: String,
    recorded: Shared,
}

impl FakePush {
    /// Start it on a free port. It runs until the test's process ends.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let recorded = Shared::default();
        let routes = Router::new()
            .route("/push/{phone}", post(receive))
            .route("/v1/projects/{project}/messages:send", post(receive))
            .route("/token", post(give_token))
            .with_state(recorded.clone());
        thread::spawn(move || {
            let runtime = runtime::Builder::new_current_thread().enable_all().build();
            runtime.unwrap().block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, routes).await.unwrap();
            });
        });
        Self {
            token_url: format!("{origin}/token"),
            origin,
            recorded,
        }
    }

    /// The settings that make a server use this in place of FCM and Google's sign-in. Web Push
    /// needs none: each phone names its own push service.
    pub fn settings(&self) -> Vec<(&str, &str)> {
        vec![
            ("TEST_FCM_URL", &self.origin),
            ("TEST_OAUTH_URL", &self.token_url),
        ]
    }

    /// Answer the next messages in these ways, in turn. After them, each is accepted again.
    pub fn reply(&self, replies: &[Reply]) {
        self.recorded.lock().unwrap().replies.extend(replies);
    }

    /// Refuse every request for an access token from now on, with this status.
    pub fn refuse_tokens(&self, status: u16) {
        let status = StatusCode::from_u16(status).unwrap();
        self.recorded.lock().unwrap().token_status = Some(status);
    }

    /// How many messages the server has sent, accepted or not.
    pub fn attempts(&self) -> usize {
        self.recorded.lock().unwrap().attempts
    }

    /// Every message accepted so far, oldest first.
    pub fn messages(&self) -> Vec<PushMessage> {
        self.recorded.lock().unwrap().messages.clone()
    }

    /// Wait for messages sent in the background, until there have been exactly `COUNT` in all.
    pub async fn wait_for<const COUNT: usize>(&self) -> [PushMessage; COUNT] {
        wait_until("the messages", || self.messages().len() >= COUNT).await;
        self.messages()
            .try_into()
            .unwrap_or_else(|messages| panic!("expected {COUNT} messages, not {messages:?}"))
    }

    /// How often the server has asked for an access token, given or not.
    pub fn token_requests(&self) -> usize {
        self.recorded.lock().unwrap().token_requests
    }

    /// The signed assertion of each access token given. The first token is
    /// `fake-access-token-1`. `ServiceAccount::claims` checks one.
    pub fn assertions(&self) -> Vec<String> {
        self.recorded.lock().unwrap().assertions.clone()
    }
}

/// A push service's endpoint, or FCM.
async fn receive(
    State(recorded): State<Shared>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let reply = {
        let mut recorded = recorded.lock().unwrap();
        recorded.attempts += 1;
        let reply = recorded.replies.pop_front().unwrap_or(Reply::Status(201));
        if matches!(reply, Reply::Status(200..300)) {
            recorded.messages.push(PushMessage {
                path: uri.path().to_owned(),
                headers,
                body,
            });
        }
        reply
    };
    match reply {
        Reply::Status(status) => (StatusCode::from_u16(status).unwrap(), REFUSAL).into_response(),
        Reply::Silence => pending().await,
    }
}

/// Google's OAuth token endpoint: a new access token, good for an hour.
async fn give_token(State(recorded): State<Shared>, form: Bytes) -> Response {
    let mut recorded = recorded.lock().unwrap();
    recorded.token_requests += 1;
    if let Some(status) = recorded.token_status {
        return (status, REFUSAL).into_response();
    }
    let field = |name: &str| {
        form_urlencoded::parse(&form)
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    let (Some(JWT_BEARER), Some(assertion)) = (field("grant_type").as_deref(), field("assertion"))
    else {
        return (StatusCode::BAD_REQUEST, REFUSAL).into_response();
    };
    recorded.assertions.push(assertion);
    let token = format!("fake-access-token-{}", recorded.assertions.len());
    let answer = json!({"access_token": token, "expires_in": 3600, "token_type": "Bearer"});
    axum::Json(answer).into_response()
}
