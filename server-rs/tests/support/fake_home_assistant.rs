//! Home Assistant on this machine: its MQTT broker, as Mosquitto is, and its REST API. Each
//! records what the server sent it.
//!
//! ```ignore
//! let home = FakeHomeAssistant::start();
//! let server = Server::start_with(&home.settings());
//! home.broker.wait_for_retained("rollcall/totals", |totals| totals.contains("\"open\":1")).await;
//! home.broker.publish("homeassistant/status", "online", false);   // Home Assistant restarted
//! let [event] = home.api.wait_for_events().await;
//! ```
//!
//! The broker speaks MQTT 3.1.1 without encryption, or with it through `with_tls`, with one user. It keeps retained messages,
//! passes each message on to everyone who subscribed to a matching filter, and sends a client's
//! will when its connection ends without a goodbye. Both run on their own threads until the
//! test's process ends.

use std::collections::{BTreeMap, VecDeque};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::thread;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use bytes::BytesMut;
use openssl::ssl::Ssl;
use rumqttc::mqttbytes::v4::{
    ConnAck, ConnectReturnCode, Packet, PubAck, Publish, SubAck, SubscribeReasonCode,
};
use rumqttc::mqttbytes::{Error, QoS};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_openssl::SslStream;

use super::certificate::own_certificate;
use super::waiting::wait_until;

pub const BROKER_USER: &str = "ha-user";
pub const BROKER_PASSWORD: &str = "broker-pass-5678";
pub const TOKEN: &str = "ha-token-value-1234";
const LARGEST: usize = 16 * 1024 * 1024;

pub struct FakeHomeAssistant {
    pub broker: FakeHaBroker,
    pub api: FakeHaApi,
}

impl FakeHomeAssistant {
    pub fn start() -> Self {
        Self {
            broker: FakeHaBroker::start(),
            api: FakeHaApi::start(),
        }
    }

    /// The settings that point a server at both.
    pub fn settings(&self) -> Vec<(&'static str, String)> {
        let mut settings = self.broker.settings();
        settings.extend(self.api.settings());
        settings
    }
}

/// The settings as `Server::start_with` takes them.
pub fn borrowed<'a>(settings: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    settings
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect()
}

// --- The broker --------------------------------------------------------------------------------

/// A message that a client sent the broker.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub topic: String,
    pub payload: String,
    pub qos: u8,
    pub retain: bool,
}

/// Someone who logged in, or tried to.
#[derive(Clone, Debug)]
pub struct Client {
    pub id: String,
    pub user: Option<String>,
    pub password: Option<String>,
    pub keep_alive: u16,
    /// Its will: topic, payload, QoS and retain.
    pub will: Option<Sent>,
    /// What it subscribed to, in order.
    pub filters: Vec<String>,
    /// Whether it said goodbye.
    pub left_cleanly: bool,
}

struct Subscriber {
    filter: String,
    /// None hangs up.
    to: UnboundedSender<Option<Packet>>,
}

#[derive(Default)]
struct BrokerState {
    clients: Vec<Client>,
    sent: Vec<Sent>,
    retained: BTreeMap<String, String>,
    subscribers: Vec<Subscriber>,
    connections: Vec<UnboundedSender<Option<Packet>>>,
    /// How the next logins are answered, in turn, before they are checked.
    answers: VecDeque<ConnectReturnCode>,
}

impl BrokerState {
    fn publish(&mut self, topic: &str, payload: &str, retain: bool) {
        if retain {
            if payload.is_empty() {
                self.retained.remove(topic);
            } else {
                self.retained.insert(topic.to_owned(), payload.to_owned());
            }
        }
        // To a subscription that was already there, a message isn't retained (MQTT 3.1.1).
        let packet = Publish::new(topic, QoS::AtMostOnce, payload.as_bytes().to_vec());
        for subscriber in &self.subscribers {
            if matches(&subscriber.filter, topic) {
                let _ = subscriber.to.send(Some(Packet::Publish(packet.clone())));
            }
        }
    }
}

/// Whether an MQTT topic filter, with `+` and `#`, takes this topic.
pub fn matches(filter: &str, topic: &str) -> bool {
    let mut topic = topic.split('/');
    for part in filter.split('/') {
        match (part, topic.next()) {
            ("#", _) => return true,
            ("+", Some(_)) => {}
            (part, Some(level)) if part == level => {}
            _ => return false,
        }
    }
    topic.next().is_none()
}

pub struct FakeHaBroker {
    pub port: u16,
    state: Arc<Mutex<BrokerState>>,
}

impl FakeHaBroker {
    /// Start it on a free port.
    pub fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::<Mutex<BrokerState>>::default();
        let shared = state.clone();
        thread::spawn(move || {
            let runtime = runtime::Builder::new_current_thread().enable_all().build();
            runtime.unwrap().block_on(async {
                let listener = TcpListener::from_std(listener).unwrap();
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    tokio::spawn(talk(stream, shared.clone()));
                }
            });
        });
        Self { port, state }
    }

    pub fn url(&self) -> String {
        format!("mqtt://127.0.0.1:{}", self.port)
    }

    /// An `mqtts://` address that leads here, with a certificate the broker made for itself,
    /// and that certificate in PEM.
    pub fn with_tls(&self) -> (String, Vec<u8>) {
        let (certificate, acceptor) = own_certificate();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!(
            "mqtts://127.0.0.1:{}",
            listener.local_addr().unwrap().port()
        );
        let port = self.port;
        thread::spawn(move || {
            let runtime = runtime::Builder::new_current_thread().enable_all().build();
            runtime.unwrap().block_on(async {
                let listener = TcpListener::from_std(listener).unwrap();
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    let ssl = Ssl::new(acceptor.context()).unwrap();
                    let mut outside = SslStream::new(ssl, stream).unwrap();
                    tokio::spawn(async move {
                        // A client that doesn't trust the certificate goes here.
                        if Pin::new(&mut outside).accept().await.is_err() {
                            return;
                        }
                        let mut inside = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                        let _ = tokio::io::copy_bidirectional(&mut outside, &mut inside).await;
                    });
                }
            });
        });
        (url, certificate.to_pem().unwrap())
    }

    pub fn settings(&self) -> Vec<(&'static str, String)> {
        vec![
            ("MQTT_URL", self.url()),
            ("MQTT_USER", BROKER_USER.to_owned()),
            ("MQTT_PASSWORD", BROKER_PASSWORD.to_owned()),
        ]
    }

    /// Answer the next logins so, in turn, whatever they send.
    pub fn answer_logins(&self, answers: &[ConnectReturnCode]) {
        self.state.lock().unwrap().answers.extend(answers);
    }

    /// Send a message to every subscriber, as another client such as Home Assistant would.
    pub fn publish(&self, topic: &str, payload: &str, retain: bool) {
        self.state.lock().unwrap().publish(topic, payload, retain);
    }

    /// End every connection, as a broker that restarts does. Each client's will is sent.
    pub fn hang_up(&self) {
        for connection in self.state.lock().unwrap().connections.drain(..) {
            let _ = connection.send(None);
        }
    }

    /// The retained messages, by topic.
    pub fn retained(&self) -> BTreeMap<String, String> {
        self.state.lock().unwrap().retained.clone()
    }

    /// What clients sent, in order.
    pub fn sent(&self) -> Vec<Sent> {
        self.state.lock().unwrap().sent.clone()
    }

    pub fn clients(&self) -> Vec<Client> {
        self.state.lock().unwrap().clients.clone()
    }

    /// The clients that logged in now.
    pub fn connected(&self) -> usize {
        self.state.lock().unwrap().connections.len()
    }

    pub async fn wait_for_retained(&self, topic: &str, done: impl Fn(&str) -> bool) -> String {
        let found = || self.retained().get(topic).cloned();
        wait_until(&format!("{topic} retained"), || {
            found().is_some_and(|it| done(&it))
        })
        .await;
        found().unwrap()
    }

    pub async fn wait_for_clients(&self, count: usize) {
        wait_until(&format!("{count} clients"), || {
            self.clients().len() >= count
        })
        .await;
    }

    pub async fn wait_for_subscriptions(&self, client: usize, count: usize) {
        let what = format!("{count} subscriptions");
        let done = || {
            self.clients()
                .get(client)
                .is_some_and(|it| it.filters.len() >= count)
        };
        wait_until(&what, done).await;
    }

    pub async fn wait_until_connected(&self, count: usize) {
        wait_until(&format!("{count} connected"), || self.connected() == count).await;
    }
}

/// One client's connection.
async fn talk(
    mut stream: TcpStream,
    state: Arc<Mutex<BrokerState>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (to, mut outgoing) = unbounded_channel();
    let mut received = BytesMut::new();
    let mut number = None;
    let mut goodbye = false;
    loop {
        let packet = match Packet::read(&mut received, LARGEST) {
            Ok(packet) => packet,
            Err(Error::InsufficientBytes(_)) => {
                tokio::select! {
                    read = stream.read_buf(&mut received) => if read? == 0 { break },
                    packet = outgoing.recv() => match packet.flatten() {
                        Some(packet) => send(&mut stream, packet).await?,
                        None => break,
                    },
                }
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        match packet {
            Packet::Connect(connect) => {
                let login = connect.login.clone();
                let user = login.as_ref().map(|it| it.username.clone());
                let user = user.filter(|it| !it.is_empty());
                let password = login.map(|it| it.password).filter(|it| !it.is_empty());
                let will = connect.last_will.map(|will| Sent {
                    topic: will.topic,
                    payload: String::from_utf8(will.message.to_vec()).unwrap(),
                    qos: will.qos as u8,
                    retain: will.retain,
                });
                let code = {
                    let mut state = state.lock().unwrap();
                    let accepted = user.as_deref() == Some(BROKER_USER)
                        && password.as_deref() == Some(BROKER_PASSWORD);
                    let code = state.answers.pop_front().unwrap_or(if accepted {
                        ConnectReturnCode::Success
                    } else {
                        ConnectReturnCode::NotAuthorized
                    });
                    state.clients.push(Client {
                        id: connect.client_id,
                        user,
                        password,
                        keep_alive: connect.keep_alive,
                        will,
                        filters: Vec::new(),
                        left_cleanly: false,
                    });
                    if code == ConnectReturnCode::Success {
                        number = Some(state.clients.len() - 1);
                        state.connections.push(to.clone());
                    }
                    code
                };
                send(&mut stream, Packet::ConnAck(ConnAck::new(code, false))).await?;
                if number.is_none() {
                    break;
                }
            }
            Packet::Subscribe(subscribe) => {
                let codes = vec![SubscribeReasonCode::Success(QoS::AtMostOnce)];
                send(
                    &mut stream,
                    Packet::SubAck(SubAck::new(subscribe.pkid, codes)),
                )
                .await?;
                let mut state = state.lock().unwrap();
                for filter in subscribe.filters {
                    let filter = filter.path;
                    state.clients[number.unwrap()].filters.push(filter.clone());
                    for (topic, payload) in &state.retained {
                        if matches(&filter, topic) {
                            let mut packet = Publish::new(topic, QoS::AtMostOnce, payload.clone());
                            packet.retain = true;
                            let _ = to.send(Some(Packet::Publish(packet)));
                        }
                    }
                    state.subscribers.push(Subscriber {
                        filter,
                        to: to.clone(),
                    });
                }
            }
            Packet::Publish(message) => {
                if message.qos == QoS::AtLeastOnce {
                    send(&mut stream, Packet::PubAck(PubAck::new(message.pkid))).await?;
                }
                let sent = Sent {
                    topic: message.topic,
                    payload: String::from_utf8(message.payload.to_vec()).unwrap(),
                    qos: message.qos as u8,
                    retain: message.retain,
                };
                let mut state = state.lock().unwrap();
                state.publish(&sent.topic, &sent.payload, sent.retain);
                state.sent.push(sent);
            }
            Packet::PingReq => send(&mut stream, Packet::PingResp).await?,
            Packet::Disconnect => {
                goodbye = true;
                break;
            }
            other => return Err(format!("the fake doesn't know this: {other:?}").into()),
        }
    }
    leave(&state, &to, number, goodbye);
    let _ = stream.shutdown().await;
    Ok(())
}

/// A connection ended. Without a goodbye, the client's will is sent.
fn leave(
    state: &Mutex<BrokerState>,
    to: &UnboundedSender<Option<Packet>>,
    number: Option<usize>,
    goodbye: bool,
) {
    let mut state = state.lock().unwrap();
    state.subscribers.retain(|it| !it.to.same_channel(to));
    state.connections.retain(|it| !it.same_channel(to));
    if let Some(number) = number {
        state.clients[number].left_cleanly = goodbye;
        let will = state.clients[number].will.clone();
        if let Some(will) = will.filter(|_| !goodbye) {
            state.publish(&will.topic, &will.payload, will.retain);
        }
    }
}

async fn send(
    stream: &mut TcpStream,
    packet: Packet,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut bytes = BytesMut::new();
    packet.write(&mut bytes, LARGEST)?;
    stream.write_all(&bytes).await?;
    stream.flush().await?;
    Ok(())
}

// --- The REST API ------------------------------------------------------------------------------

/// A request that the API received.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub content_type: Option<String>,
    pub body: String,
}

impl Request {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }

    /// The event's type, for a request that fired one.
    pub fn event(&self) -> Option<&str> {
        self.path.strip_prefix("/api/events/")
    }
}

/// An answer: status, headers and body.
type Answer = (u16, Vec<(String, String)>, String);

#[derive(Default)]
struct ApiState {
    requests: Vec<Request>,
    /// What a path is answered with, from now on.
    answers: BTreeMap<String, Answer>,
    /// How the next requests to fire an event are answered, in turn.
    event_answers: VecDeque<u16>,
    /// Entities, as `/api/states` gives them.
    states: Value,
}

pub struct FakeHaApi {
    pub url: String,
    state: Arc<Mutex<ApiState>>,
}

impl FakeHaApi {
    pub fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(ApiState {
            states: json!([]),
            ..ApiState::default()
        }));
        let routes = Router::new().fallback(answer).with_state(state.clone());
        thread::spawn(move || {
            let runtime = runtime::Builder::new_current_thread().enable_all().build();
            runtime.unwrap().block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, routes).await.unwrap();
            });
        });
        Self { url, state }
    }

    pub fn settings(&self) -> Vec<(&'static str, String)> {
        vec![("HA_URL", self.url.clone()), ("HA_TOKEN", TOKEN.to_owned())]
    }

    /// Answer every request to `path` so from now on.
    pub fn answer(&self, path: &str, status: u16, headers: &[(&str, &str)], body: &str) {
        let headers = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        let answer = (status, headers.collect(), body.to_owned());
        self.state
            .lock()
            .unwrap()
            .answers
            .insert(path.to_owned(), answer);
    }

    /// Answer the next requests that fire an event with these statuses, in turn.
    pub fn answer_events(&self, statuses: &[u16]) {
        self.state.lock().unwrap().event_answers.extend(statuses);
    }

    /// The entities it has.
    pub fn set_states(&self, states: Value) {
        self.state.lock().unwrap().states = states;
    }

    pub fn requests(&self) -> Vec<Request> {
        self.state.lock().unwrap().requests.clone()
    }

    /// The requests that fired an event, and were answered with a success.
    pub fn events(&self) -> Vec<Request> {
        let requests = self.requests().into_iter();
        requests
            .filter(|it| it.event().is_some() && it.method == "POST")
            .collect()
    }

    pub async fn wait_for_requests(&self, count: usize) -> Vec<Request> {
        wait_until(&format!("{count} requests"), || {
            self.requests().len() >= count
        })
        .await;
        self.requests()
    }

    /// Wait until there have been exactly `COUNT` requests that fired an event.
    pub async fn wait_for_events<const COUNT: usize>(&self) -> [Request; COUNT] {
        wait_until("the events", || self.events().len() >= COUNT).await;
        self.events()
            .try_into()
            .unwrap_or_else(|events| panic!("expected {COUNT} events, not {events:?}"))
    }
}

async fn answer(
    State(state): State<Arc<Mutex<ApiState>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let header = |name: &str| headers.get(name).map(|it| it.to_str().unwrap().to_owned());
    let request = Request {
        method: method.to_string(),
        path: uri.path().to_owned(),
        authorization: header("authorization"),
        content_type: header("content-type"),
        body: String::from_utf8(body.to_vec()).unwrap(),
    };
    let mut state = state.lock().unwrap();
    let path = request.path.clone();
    let is_event = request.event().is_some();
    state.requests.push(request.clone());
    let refused = request.authorization.as_deref() != Some(&format!("Bearer {TOKEN}"));
    if let Some((status, headers, body)) = state.answers.get(&path).cloned() {
        let mut answer = (StatusCode::from_u16(status).unwrap(), body).into_response();
        for (name, value) in headers {
            answer.headers_mut().insert(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
        }
        return answer;
    }
    if refused {
        return (StatusCode::UNAUTHORIZED, "401: Unauthorized").into_response();
    }
    if is_event {
        let status = state.event_answers.pop_front().unwrap_or(200);
        if status != 200 {
            state.requests.pop();
            state.requests.push(Request {
                method: "FAILED".to_owned(),
                ..request
            });
            return StatusCode::from_u16(status).unwrap().into_response();
        }
        let event = path.trim_start_matches("/api/events/");
        let message = json!({"message": format!("Event {event} fired.")});
        return (StatusCode::OK, message.to_string()).into_response();
    }
    match path.as_str() {
        "/api/" => (StatusCode::OK, r#"{"message": "API running."}"#).into_response(),
        "/api/states" => (StatusCode::OK, state.states.to_string()).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
