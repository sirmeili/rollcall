//! An MQTT 3.1.1 client for one connection that is already open, such as a TLS connection whose
//! certificate has been checked. It sends and receives at QoS 0, which is all a printer uses.
//!
//! The messages are read and written by rumqttc. Its own client isn't used, because it opens the
//! connection itself and sends the login at once, before the printer's certificate can be
//! compared with the pinned one (ADR-0012).

use std::fmt::{self, Display};
use std::io;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use rumqttc::mqttbytes::v4::{Connect, ConnectReturnCode, Packet, Publish, Subscribe};
use rumqttc::mqttbytes::{Error as Malformed, QoS};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, sleep_until, timeout};

/// The other side ends a connection that has been silent for one and a half times this.
const KEEP_ALIVE: Duration = Duration::from_secs(60);
/// How long an answer to a login, a subscription or a ping may take.
const PATIENCE: Duration = Duration::from_secs(10);
/// The largest message there can be. What is too large to use is for the caller to say.
const LARGEST: usize = 256 * 1024 * 1024;

/// Why a connection failed. It never holds the login.
#[derive(Debug)]
pub enum MqttError {
    /// The login wasn't accepted, for this reason.
    Refused(ConnectReturnCode),
    Lost(io::Error),
    TimedOut,
    Closed,
    Malformed(Malformed),
}

impl Display for MqttError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(code) => formatter.write_str(refusal(*code)),
            Self::Lost(error) => error.fmt(formatter),
            Self::TimedOut => formatter.write_str("Operation timed out"),
            Self::Closed => formatter.write_str("Disconnected during message iteration"),
            Self::Malformed(error) => write!(formatter, "not MQTT: {error}"),
        }
    }
}

impl std::error::Error for MqttError {}

impl From<io::Error> for MqttError {
    fn from(error: io::Error) -> Self {
        Self::Lost(error)
    }
}

impl From<Malformed> for MqttError {
    fn from(error: Malformed) -> Self {
        Self::Malformed(error)
    }
}

pub struct Login<'a> {
    pub client_id: String,
    pub user: &'a str,
    pub password: &'a str,
}

pub struct Message {
    pub topic: String,
    pub payload: Bytes,
}

pub struct Mqtt<Stream> {
    stream: Stream,
    received: BytesMut,
    /// When to send a ping, or give up if the last one hasn't been answered.
    next_ping: Instant,
    ping_unanswered: bool,
}

impl<Stream: AsyncRead + AsyncWrite + Unpin> Mqtt<Stream> {
    /// Log in on an open connection.
    pub async fn connect(stream: Stream, login: Login<'_>) -> Result<Self, MqttError> {
        let mut mqtt = Self {
            stream,
            received: BytesMut::new(),
            next_ping: Instant::now() + KEEP_ALIVE,
            ping_unanswered: false,
        };
        let mut connect = Connect::new(login.client_id);
        connect.keep_alive = KEEP_ALIVE.as_secs() as u16;
        connect.set_login(login.user, login.password);
        mqtt.send(Packet::Connect(connect)).await?;
        match mqtt.answer().await? {
            Packet::ConnAck(answer) if answer.code == ConnectReturnCode::Success => Ok(mqtt),
            Packet::ConnAck(answer) => Err(MqttError::Refused(answer.code)),
            _ => Err(Malformed::IncorrectPacketFormat.into()),
        }
    }

    pub async fn subscribe(&mut self, topic: &str) -> Result<(), MqttError> {
        let mut subscribe = Subscribe::new(topic, QoS::AtMostOnce);
        // Any number but 0, which MQTT doesn't allow.
        subscribe.pkid = 1;
        self.send(Packet::Subscribe(subscribe)).await
    }

    pub async fn publish(&mut self, topic: &str, payload: &str) -> Result<(), MqttError> {
        let publish = Publish::new(topic, QoS::AtMostOnce, payload);
        self.send(Packet::Publish(publish)).await
    }

    /// Wait for the next message, and keep the connection alive meanwhile. Nothing is lost if
    /// the caller stops waiting.
    pub async fn next(&mut self) -> Result<Message, MqttError> {
        loop {
            let packet = tokio::select! {
                packet = read(&mut self.stream, &mut self.received) => packet?,
                () = sleep_until(self.next_ping) => {
                    self.ping().await?;
                    continue;
                }
            };
            match packet {
                Packet::Publish(message) => {
                    return Ok(Message {
                        topic: message.topic,
                        payload: message.payload,
                    });
                }
                Packet::PingResp => {
                    self.ping_unanswered = false;
                    self.next_ping = Instant::now() + KEEP_ALIVE;
                }
                // The answer to a subscription: a refused one brings no messages, as in Python.
                _ => {}
            }
        }
    }

    /// Say goodbye. The other side has nothing left to do, so a failure doesn't matter.
    pub async fn disconnect(mut self) {
        let _ = self.send(Packet::Disconnect).await;
        let _ = timeout(PATIENCE, self.stream.shutdown()).await;
    }

    async fn ping(&mut self) -> Result<(), MqttError> {
        if self.ping_unanswered {
            return Err(MqttError::TimedOut);
        }
        self.send(Packet::PingReq).await?;
        self.ping_unanswered = true;
        self.next_ping = Instant::now() + PATIENCE;
        Ok(())
    }

    async fn send(&mut self, packet: Packet) -> Result<(), MqttError> {
        let mut bytes = BytesMut::new();
        packet.write(&mut bytes, LARGEST)?;
        let sending = async {
            self.stream.write_all(&bytes).await?;
            self.stream.flush().await
        };
        timeout(PATIENCE, sending)
            .await
            .map_err(|_| MqttError::TimedOut)??;
        Ok(())
    }

    async fn answer(&mut self) -> Result<Packet, MqttError> {
        let reading = read(&mut self.stream, &mut self.received);
        timeout(PATIENCE, reading)
            .await
            .map_err(|_| MqttError::TimedOut)?
    }
}

/// Read until there is a whole packet. What has arrived of the next one stays in `received`.
async fn read(
    stream: &mut (impl AsyncRead + Unpin),
    received: &mut BytesMut,
) -> Result<Packet, MqttError> {
    loop {
        match Packet::read(received, LARGEST) {
            Ok(packet) => return Ok(packet),
            Err(Malformed::InsufficientBytes(_)) => {}
            Err(error) => return Err(error.into()),
        }
        if stream.read_buf(received).await? == 0 {
            return Err(MqttError::Closed);
        }
    }
}

/// The words the Python tools used.
fn refusal(code: ConnectReturnCode) -> &'static str {
    match code {
        ConnectReturnCode::Success => "[code:0] Success",
        ConnectReturnCode::RefusedProtocolVersion => "[code:132] Unsupported protocol version",
        ConnectReturnCode::BadClientId => "[code:133] Client identifier not valid",
        ConnectReturnCode::ServiceUnavailable => "[code:136] Server unavailable",
        ConnectReturnCode::BadUserNamePassword => "[code:134] Bad user name or password",
        ConnectReturnCode::NotAuthorized => "[code:135] Not authorized",
    }
}

#[cfg(test)]
mod tests {
    use rumqttc::mqttbytes::v4::ConnAck;
    use tokio::io::{DuplexStream, duplex};

    use super::*;

    const LOGIN: Login = Login {
        client_id: String::new(),
        user: "bblp",
        password: "code",
    };

    /// The other side of a connection.
    struct Broker(DuplexStream, BytesMut);

    impl Broker {
        async fn receive(&mut self) -> Packet {
            read(&mut self.0, &mut self.1).await.unwrap()
        }

        async fn send(&mut self, packet: Packet) {
            let mut bytes = BytesMut::new();
            packet.write(&mut bytes, LARGEST).unwrap();
            self.0.write_all(&bytes).await.unwrap();
        }
    }

    fn new_connection() -> (DuplexStream, Broker) {
        let (ours, theirs) = duplex(4096);
        (ours, Broker(theirs, BytesMut::new()))
    }

    async fn logged_in() -> (Mqtt<DuplexStream>, Broker) {
        let (ours, mut broker) = new_connection();
        let accept = Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false));
        let (mqtt, ()) = tokio::join!(Mqtt::connect(ours, LOGIN), broker.send(accept));
        assert!(matches!(broker.receive().await, Packet::Connect(_)));
        (mqtt.ok().unwrap(), broker)
    }

    /// `start_paused`: the time passes at once when nothing else happens.
    #[tokio::test(start_paused = true)]
    async fn a_silent_connection_is_kept_alive() {
        let (mut mqtt, mut broker) = logged_in().await;
        let start = Instant::now();
        let answering = async {
            for minute in 1..=3 {
                assert_eq!(broker.receive().await, Packet::PingReq);
                assert_eq!(start.elapsed().as_secs(), minute * 60);
                broker.send(Packet::PingResp).await;
            }
            let message = Publish::new("topic", QoS::AtMostOnce, "hello");
            broker.send(Packet::Publish(message)).await;
        };

        let (message, ()) = tokio::join!(mqtt.next(), answering);

        let message = message.ok().unwrap();
        assert_eq!(message.topic, "topic");
        assert_eq!(message.payload, "hello");
    }

    #[tokio::test(start_paused = true)]
    async fn a_broker_that_stops_answering_is_given_up() {
        let (mut mqtt, _broker) = logged_in().await;
        let start = Instant::now();

        let error = mqtt.next().await.err().unwrap();

        assert_eq!(error.to_string(), "Operation timed out");
        assert_eq!(start.elapsed().as_secs(), 70);
    }

    #[tokio::test(start_paused = true)]
    async fn a_login_that_is_not_accepted_fails() {
        let refuse = |code| Packet::ConnAck(ConnAck::new(code, false));
        for (answer, expected) in [
            (
                Some(refuse(ConnectReturnCode::BadUserNamePassword)),
                "[code:134] Bad user name or password",
            ),
            (
                Some(refuse(ConnectReturnCode::NotAuthorized)),
                "[code:135] Not authorized",
            ),
            (Some(Packet::PingResp), "not MQTT: Incorrect packet format"),
            (None, "Operation timed out"),
        ] {
            let (ours, mut broker) = new_connection();
            if let Some(answer) = answer {
                broker.send(answer).await;
            }
            let error = Mqtt::connect(ours, LOGIN).await.err().unwrap();
            assert_eq!(error.to_string(), expected);
        }
    }

    #[tokio::test]
    async fn the_end_of_a_connection_is_an_error() {
        let (mut mqtt, broker) = logged_in().await;
        drop(broker);
        assert!(matches!(mqtt.next().await, Err(MqttError::Closed)));

        let (mut mqtt, mut broker) = logged_in().await;
        broker.0.write_all(&[0, 0]).await.unwrap();
        assert!(matches!(mqtt.next().await, Err(MqttError::Malformed(_))));
    }
}
