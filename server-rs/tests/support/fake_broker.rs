//! An MQTT broker on this machine, as a printer has: TLS with its own certificate, one user name
//! and an access code. It passes each message on to everyone who subscribed to its topic, and
//! records it. A test can also speak for the printer itself.
//!
//! ```ignore
//! let broker = FakeBroker::start();
//! let server = Server::start_with(&[("PRINTERS", &broker.printers("P1S", "FAKE01"))]);
//! broker.answer_pushall("FAKE01", &full_report);      // every time the server asks
//! broker.wait_for_subscriber("device/FAKE01/report").await;
//! broker.publish("device/FAKE01/report", &change);    // a report now
//! ```
//!
//! It runs on its own thread until the test's process ends.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::thread;

use bytes::BytesMut;
use openssl::asn1::Asn1Time;
use openssl::hash::MessageDigest;
use openssl::pkey::{PKey, Private};
use openssl::rsa::Rsa;
use openssl::ssl::{Ssl, SslAcceptor, SslMethod};
use openssl::x509::{X509, X509NameBuilder};
use rumqttc::mqttbytes::v4::{
    ConnAck, ConnectReturnCode, Packet, Publish, SubAck, SubscribeReasonCode,
};
use rumqttc::mqttbytes::{Error, QoS};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_openssl::SslStream;

use super::waiting::wait_until;

pub const USER: &str = "bblp";
pub const ACCESS_CODE: &str = "fake-access-code";
const LARGEST: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub topic: String,
    pub payload: String,
}

/// Someone who tried to log in.
#[derive(Clone, Debug)]
pub struct Client {
    pub id: String,
    pub user: String,
    pub access_code: String,
}

struct Subscriber {
    topic: String,
    /// None hangs up.
    to: UnboundedSender<Option<Packet>>,
}

#[derive(Default)]
struct State {
    connections: usize,
    clients: Vec<Client>,
    messages: Vec<Message>,
    subscribers: Vec<Subscriber>,
    /// The answer to `pushall`, by its topic.
    full_reports: HashMap<String, Message>,
}

impl State {
    /// Record a message and pass it on.
    fn publish(&mut self, message: Message) {
        let packet = Publish::new(&message.topic, QoS::AtMostOnce, message.payload.clone());
        for subscriber in &self.subscribers {
            if subscriber.topic == message.topic {
                // An error is a client that has left.
                let _ = subscriber.to.send(Some(Packet::Publish(packet.clone())));
            }
        }
        let is_pushall = serde_json::from_str(&message.payload)
            .is_ok_and(|value: Value| value["pushing"]["command"] == "pushall");
        let answer = self.full_reports.get(&message.topic).cloned();
        self.messages.push(message);
        if let Some(answer) = answer.filter(|_| is_pushall) {
            self.publish(answer);
        }
    }
}

pub struct FakeBroker {
    pub port: u16,
    /// The fingerprint of its certificate, which the server pins.
    pub sha256: String,
    state: Arc<Mutex<State>>,
}

impl FakeBroker {
    /// Start it on a free port.
    pub fn start() -> Self {
        let (certificate, key) = new_certificate();
        let digest = certificate.digest(MessageDigest::sha256()).unwrap();
        let sha256 = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut acceptor = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server()).unwrap();
        acceptor.set_certificate(&certificate).unwrap();
        acceptor.set_private_key(&key).unwrap();
        let acceptor = acceptor.build();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::<Mutex<State>>::default();
        let shared = state.clone();
        thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let listener = TcpListener::from_std(listener).unwrap();
                loop {
                    let accepted: (TcpStream, SocketAddr) = listener.accept().await.unwrap();
                    let ssl = Ssl::new(acceptor.context()).unwrap();
                    let stream = SslStream::new(ssl, accepted.0).unwrap();
                    // An error is a client that left without a goodbye.
                    tokio::spawn(talk(stream, shared.clone()));
                }
            });
        });
        Self {
            port,
            sha256,
            state,
        }
    }

    /// A value for PRINTERS: this as a printer with a name and serial.
    pub fn printers(&self, name: &str, serial: &str) -> String {
        json!([{
            "name": name, "host": "127.0.0.1", "port": self.port,
            "serial": serial, "access_code": ACCESS_CODE,
        }])
        .to_string()
    }

    /// Answer every `pushall` for this serial with a full report, as a printer does. Without
    /// this, that is for a client such as rc-fakeprinter to do.
    pub fn answer_pushall(&self, serial: &str, full_report: &str) {
        let answer = Message {
            topic: format!("device/{serial}/report"),
            payload: full_report.to_owned(),
        };
        let mut state = self.state.lock().unwrap();
        state
            .full_reports
            .insert(format!("device/{serial}/request"), answer);
    }

    /// Send a message to everyone who has subscribed to its topic.
    pub fn publish(&self, topic: &str, payload: &str) {
        self.state.lock().unwrap().publish(Message {
            topic: topic.to_owned(),
            payload: payload.to_owned(),
        });
    }

    /// Close every subscriber's connection, as a printer that is turned off does. A client may
    /// connect again.
    pub fn hang_up(&self) {
        for subscriber in self.state.lock().unwrap().subscribers.drain(..) {
            let _ = subscriber.to.send(None);
        }
    }

    /// How often anyone connected, to log in or only to see the certificate.
    pub fn connections(&self) -> usize {
        self.state.lock().unwrap().connections
    }

    /// Everyone who tried to log in, in order.
    pub fn clients(&self) -> Vec<Client> {
        self.state.lock().unwrap().clients.clone()
    }

    /// Every message so far, in order.
    pub fn messages(&self) -> Vec<Message> {
        self.state.lock().unwrap().messages.clone()
    }

    /// The messages on one topic.
    pub fn on(&self, topic: &str) -> Vec<String> {
        let messages = self.messages().into_iter();
        let on_topic = messages.filter(|message| message.topic == topic);
        on_topic.map(|message| message.payload).collect()
    }

    pub async fn wait_for_messages(&self, topic: &str, count: usize) -> Vec<String> {
        wait_until("the messages", || self.on(topic).len() >= count).await;
        self.on(topic)
    }

    pub async fn wait_for_subscriber(&self, topic: &str) {
        let is_there = || {
            let state = self.state.lock().unwrap();
            state.subscribers.iter().any(|one| one.topic == topic)
        };
        wait_until("a subscriber", is_there).await;
    }
}

/// One client's connection.
async fn talk(
    mut stream: SslStream<TcpStream>,
    state: Arc<Mutex<State>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    state.lock().unwrap().connections += 1;
    Pin::new(&mut stream).accept().await?;
    let (to, mut outgoing) = unbounded_channel();
    let mut received = BytesMut::new();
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
                let login = connect.login.unwrap();
                let accepted = login.validate(USER, ACCESS_CODE);
                state.lock().unwrap().clients.push(Client {
                    id: connect.client_id,
                    user: login.username,
                    access_code: login.password,
                });
                let code = if accepted {
                    ConnectReturnCode::Success
                } else {
                    ConnectReturnCode::NotAuthorized
                };
                send(&mut stream, Packet::ConnAck(ConnAck::new(code, false))).await?;
                if !accepted {
                    break;
                }
            }
            Packet::Subscribe(subscribe) => {
                let codes = vec![SubscribeReasonCode::Success(QoS::AtMostOnce)];
                let answer = SubAck::new(subscribe.pkid, codes);
                send(&mut stream, Packet::SubAck(answer)).await?;
                for filter in subscribe.filters {
                    state.lock().unwrap().subscribers.push(Subscriber {
                        topic: filter.path,
                        to: to.clone(),
                    });
                }
            }
            Packet::Publish(message) => state.lock().unwrap().publish(Message {
                topic: message.topic,
                payload: String::from_utf8(message.payload.to_vec()).unwrap(),
            }),
            Packet::PingReq => send(&mut stream, Packet::PingResp).await?,
            Packet::Disconnect => break,
            other => return Err(format!("the fake doesn't know this: {other:?}").into()),
        }
    }
    state
        .lock()
        .unwrap()
        .subscribers
        .retain(|subscriber| !subscriber.to.same_channel(&to));
    stream.shutdown().await?;
    Ok(())
}

async fn send(
    stream: &mut SslStream<TcpStream>,
    packet: Packet,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut bytes = BytesMut::new();
    packet.write(&mut bytes, LARGEST)?;
    stream.write_all(&bytes).await?;
    stream.flush().await?;
    Ok(())
}

/// A certificate that no authority signed, and its key.
fn new_certificate() -> (X509, PKey<Private>) {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "fake-printer").unwrap();
    let name = name.build();
    let mut certificate = X509::builder().unwrap();
    certificate.set_subject_name(&name).unwrap();
    certificate.set_issuer_name(&name).unwrap();
    certificate.set_pubkey(&key).unwrap();
    let (start, end) = (Asn1Time::days_from_now(0), Asn1Time::days_from_now(1));
    certificate.set_not_before(&start.unwrap()).unwrap();
    certificate.set_not_after(&end.unwrap()).unwrap();
    certificate.sign(&key, MessageDigest::sha256()).unwrap();
    (certificate.build(), key)
}
