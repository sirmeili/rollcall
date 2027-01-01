//! An MQTT 3.1.1 client for one connection that is already open, such as a TLS connection whose
//! certificate has been checked. A printer uses QoS 0 only. Home Assistant's broker is also sent
//! retained messages at QoS 1, and told the client's will.
//!
//! The messages are read and written by rumqttc. Its own client isn't used, because it opens the
//! connection itself and sends the login at once, before the printer's certificate can be
//! compared with the pinned one (ADR-0012).

use std::fmt::{self, Display};
use std::io;
use std::time::Duration;

use std::collections::VecDeque;

use bytes::{Bytes, BytesMut};
use rumqttc::mqttbytes::v4::{
    Connect, ConnectReturnCode, LastWill, Login as Credentials, Packet, PubAck, Publish, Subscribe,
};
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

/// How to open a session with a broker that isn't a printer's.
pub struct Opening {
    pub client_id: String,
    /// The password is only sent with a user.
    pub user: Option<String>,
    pub password: Option<String>,
    /// A topic and message the broker sends, retained at QoS 1, if the connection ends without a
    /// goodbye.
    pub will: Option<(&'static str, &'static str)>,
    pub keep_alive: Duration,
}

pub struct Message {
    pub topic: String,
    pub payload: Bytes,
    /// Whether the broker kept it, and sends it because of a new subscription.
    pub retain: bool,
}

pub struct Mqtt<Stream> {
    stream: Stream,
    received: BytesMut,
    keep_alive: Duration,
    /// When to send a ping, or give up if the last one hasn't been answered.
    next_ping: Instant,
    ping_unanswered: bool,
    /// Messages that came while an answer was awaited, or while they were acknowledged.
    waiting: VecDeque<Message>,
    /// What is still to be sent. What a caller that stopped waiting left half-sent is sent first.
    unsent: BytesMut,
    last_id: u16,
}

impl<Stream: AsyncRead + AsyncWrite + Unpin> Mqtt<Stream> {
    /// Log in on an open connection.
    pub async fn connect(stream: Stream, login: Login<'_>) -> Result<Self, MqttError> {
        let mut connect = Connect::new(login.client_id);
        connect.set_login(login.user, login.password);
        Self::start(stream, connect, KEEP_ALIVE).await
    }

    /// Open a session on an open connection.
    pub async fn open(stream: Stream, opening: Opening) -> Result<Self, MqttError> {
        let mut connect = Connect::new(opening.client_id);
        connect.login = opening
            .user
            .map(|user| Credentials::new(user, opening.password.unwrap_or_default()));
        connect.last_will = opening
            .will
            .map(|(topic, message)| LastWill::new(topic, message, QoS::AtLeastOnce, true));
        Self::start(stream, connect, opening.keep_alive).await
    }

    async fn start(
        stream: Stream,
        mut connect: Connect,
        keep_alive: Duration,
    ) -> Result<Self, MqttError> {
        let mut mqtt = Self {
            stream,
            received: BytesMut::new(),
            keep_alive,
            next_ping: Instant::now() + keep_alive,
            ping_unanswered: false,
            waiting: VecDeque::new(),
            unsent: BytesMut::new(),
            last_id: 0,
        };
        connect.keep_alive = u16::try_from(keep_alive.as_secs()).unwrap_or(u16::MAX);
        mqtt.send(Packet::Connect(connect)).await?;
        match mqtt.answer().await? {
            Packet::ConnAck(answer) if answer.code == ConnectReturnCode::Success => Ok(mqtt),
            Packet::ConnAck(answer) => Err(MqttError::Refused(answer.code)),
            _ => Err(Malformed::IncorrectPacketFormat.into()),
        }
    }

    /// Subscribe, and wait for the broker's answer. A refused subscription brings no messages.
    pub async fn subscribe_and_wait(&mut self, topic: &str) -> Result<(), MqttError> {
        let mut subscribe = Subscribe::new(topic, QoS::AtMostOnce);
        subscribe.pkid = self.next_id();
        let id = subscribe.pkid;
        self.send(Packet::Subscribe(subscribe)).await?;
        self.wait_for(|packet| matches!(packet, Packet::SubAck(answer) if answer.pkid == id))
            .await
    }

    /// Publish a message at QoS 1, and wait until the broker has it.
    pub async fn publish_and_wait(
        &mut self,
        topic: &str,
        payload: &str,
        retain: bool,
    ) -> Result<(), MqttError> {
        let mut publish = Publish::new(topic, QoS::AtLeastOnce, payload);
        publish.retain = retain;
        publish.pkid = self.next_id();
        let id = publish.pkid;
        self.send(Packet::Publish(publish)).await?;
        self.wait_for(|packet| matches!(packet, Packet::PubAck(answer) if answer.pkid == id))
            .await
    }

    /// Never 0, which MQTT doesn't allow.
    fn next_id(&mut self) -> u16 {
        self.last_id = self.last_id.checked_add(1).unwrap_or(1);
        self.last_id
    }

    /// Read until the broker sends what `wanted` takes. The messages meanwhile wait for `next`.
    async fn wait_for(&mut self, wanted: impl Fn(&Packet) -> bool) -> Result<(), MqttError> {
        let waiting = async {
            loop {
                let packet = read(&mut self.stream, &mut self.received).await?;
                if wanted(&packet) {
                    return Ok(());
                }
                if let Some(message) = self.take(packet)? {
                    self.waiting.push_back(message);
                }
                self.send_unsent().await?;
            }
        };
        timeout(PATIENCE, waiting)
            .await
            .map_err(|_| MqttError::TimedOut)?
    }

    /// A message, if the packet is one. A message at QoS 1 is to be acknowledged.
    fn take(&mut self, packet: Packet) -> Result<Option<Message>, MqttError> {
        match packet {
            Packet::Publish(message) => {
                if message.qos == QoS::AtLeastOnce {
                    self.add_unsent(Packet::PubAck(PubAck::new(message.pkid)))?;
                }
                Ok(Some(Message {
                    topic: message.topic,
                    payload: message.payload,
                    retain: message.retain,
                }))
            }
            Packet::PingResp => {
                self.ping_unanswered = false;
                self.next_ping = Instant::now() + self.keep_alive;
                Ok(None)
            }
            // The answer to a subscription: a refused one brings no messages, as in Python.
            _ => Ok(None),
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
    /// the caller stops waiting: each await leaves what it has done in `self`, so a message read
    /// waits in `waiting` and what is half-sent in `unsent`.
    pub async fn next(&mut self) -> Result<Message, MqttError> {
        loop {
            self.send_unsent().await?;
            if let Some(message) = self.waiting.pop_front() {
                return Ok(message);
            }
            let packet = tokio::select! {
                packet = read(&mut self.stream, &mut self.received) => packet?,
                () = sleep_until(self.next_ping) => {
                    self.ping()?;
                    continue;
                }
            };
            if let Some(message) = self.take(packet)? {
                self.waiting.push_back(message);
            }
        }
    }

    /// Say goodbye, and wait until the other side closes the connection, as it must on a goodbye.
    /// It has nothing left to do, so a failure doesn't matter.
    pub async fn disconnect(mut self) {
        let _ = self.send(Packet::Disconnect).await;
        let closed = async {
            self.stream.shutdown().await?;
            let mut rest = [0; 256];
            while self.stream.read(&mut rest).await? > 0 {}
            Ok::<_, std::io::Error>(())
        };
        let _ = timeout(PATIENCE, closed).await;
    }

    /// Add a ping to what is to be sent.
    fn ping(&mut self) -> Result<(), MqttError> {
        if self.ping_unanswered {
            return Err(MqttError::TimedOut);
        }
        self.add_unsent(Packet::PingReq)?;
        self.ping_unanswered = true;
        self.next_ping = Instant::now() + PATIENCE;
        Ok(())
    }

    async fn send(&mut self, packet: Packet) -> Result<(), MqttError> {
        self.add_unsent(packet)?;
        self.send_unsent().await
    }

    fn add_unsent(&mut self, packet: Packet) -> Result<(), MqttError> {
        packet.write(&mut self.unsent, LARGEST)?;
        Ok(())
    }

    /// Send what is still to be sent. `write_buf` takes off `unsent` only what it wrote, so a
    /// caller that stops waiting leaves the rest, and a TLS connection is given the same bytes
    /// again, as it needs.
    async fn send_unsent(&mut self) -> Result<(), MqttError> {
        if self.unsent.is_empty() {
            return Ok(());
        }
        let sending = async {
            while !self.unsent.is_empty() {
                if self.stream.write_buf(&mut self.unsent).await? == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
            }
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

    /// Logged in through a connection that holds only so many bytes on the way, so that what is
    /// sent waits until the other side reads it.
    async fn logged_in_through(capacity: usize) -> (Mqtt<DuplexStream>, Broker) {
        let (ours, theirs) = duplex(capacity);
        let mut broker = Broker(theirs, BytesMut::new());
        let accept = Packet::ConnAck(ConnAck::new(ConnectReturnCode::Success, false));
        let answering = async {
            assert!(matches!(broker.receive().await, Packet::Connect(_)));
            broker.send(accept).await;
        };
        let (mqtt, ()) = tokio::join!(Mqtt::connect(ours, LOGIN), answering);
        (mqtt.ok().unwrap(), broker)
    }

    #[tokio::test(start_paused = true)]
    async fn a_message_is_kept_when_the_caller_stops_waiting_while_it_is_acknowledged() {
        let (mut mqtt, mut broker) = logged_in_through(2).await;
        let mut message = Publish::new("topic", QoS::AtLeastOnce, "hello");
        message.pkid = 7;

        // The broker doesn't read the acknowledgement yet, so it can't all be sent.
        let waiting = timeout(Duration::from_secs(1), mqtt.next());
        let (stopped, ()) = tokio::join!(waiting, broker.send(Packet::Publish(message)));
        assert!(stopped.is_err());

        let both = timeout(Duration::from_secs(120), async {
            tokio::join!(mqtt.next(), broker.receive())
        });
        let (message, acknowledged) = both.await.unwrap();
        assert_eq!(message.ok().unwrap().payload, "hello");
        assert_eq!(acknowledged, Packet::PubAck(PubAck::new(7)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_ping_is_sent_whole_when_the_caller_stops_waiting_while_it_is_sent() {
        let (mut mqtt, mut broker) = logged_in_through(1).await;

        // A minute on, the ping is due, and only its first byte fits on the way.
        let stopped = timeout(Duration::from_secs(61), mqtt.next()).await;
        assert!(stopped.is_err());

        let answering = async {
            assert_eq!(broker.receive().await, Packet::PingReq);
            broker.send(Packet::PingResp).await;
            let message = Publish::new("topic", QoS::AtMostOnce, "hello");
            broker.send(Packet::Publish(message)).await;
        };
        // Bounded, so that a broker left waiting for the rest of a packet fails the test.
        let both = timeout(Duration::from_secs(120), async {
            tokio::join!(mqtt.next(), answering)
        });
        let (message, ()) = both.await.unwrap();
        assert_eq!(message.ok().unwrap().payload, "hello");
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

    /// A connection that takes no more bytes, and has none to read.
    struct Full;

    impl AsyncRead for Full {
        fn poll_read(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Pending
        }
    }

    impl AsyncWrite for Full {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &[u8],
        ) -> std::task::Poll<io::Result<usize>> {
            std::task::Poll::Ready(Ok(0))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_connection_that_takes_nothing_is_lost() {
        let error = Mqtt::connect(Full, LOGIN).await.err().unwrap();

        assert!(
            matches!(&error, MqttError::Lost(lost) if lost.kind() == io::ErrorKind::WriteZero),
            "{error:?}"
        );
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
