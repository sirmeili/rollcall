//! A session with Home Assistant's MQTT broker: over TCP for `mqtt://`, and over TLS for
//! `mqtts://`, where the broker's certificate must be one the system trusts, for its host.

use std::io;
use std::pin::Pin;
use std::time::Duration;

use openssl::ssl::{SslConnector, SslMethod};
use rumqttc::mqttbytes::v4::ConnectReturnCode;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_openssl::SslStream;

use super::config::Broker;
use super::entities::{AVAILABILITY_TOPIC, OFFLINE};
use crate::decoder::to_hex;
use crate::mqtt::{Mqtt, MqttError, Opening};
use crate::{python, random};

/// How long connecting and logging in may take.
const PATIENCE: Duration = Duration::from_secs(10);
const KEEP_ALIVE: Duration = Duration::from_secs(60);

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

pub type Session = Mqtt<Box<dyn Stream>>;

/// What a try to use the broker found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Unreachable,
    /// It didn't take the user name or password.
    Refused,
    /// It answered with any other refusal.
    Error,
}

impl Outcome {
    pub fn of(error: &MqttError) -> Self {
        match error {
            MqttError::Refused(
                ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized,
            ) => Self::Refused,
            MqttError::Refused(_) => Self::Error,
            _ => Self::Unreachable,
        }
    }
}

/// An identifier that starts with `start`, and is new each time.
pub fn client_id(start: &str) -> Result<String, MqttError> {
    let random: [u8; 4] = random::bytes().map_err(io::Error::other)?;
    Ok(format!("{start}-{}", to_hex(&random).to_lowercase()))
}

/// The words Python used for what went wrong. Never the password.
pub fn failure(error: &MqttError) -> String {
    match error {
        MqttError::Lost(error) => python::os_error(error),
        other => other.to_string(),
    }
}

/// Connect and log in. With `will`, the broker is told to publish `offline` for the server's
/// entities if the connection ends without a goodbye.
pub async fn open(broker: &Broker, client_id: String, will: bool) -> Result<Session, MqttError> {
    let opening = async {
        let stream = connect(broker).await?;
        let opening = Opening {
            client_id,
            user: broker.user.clone(),
            password: broker.password.clone(),
            will: will.then_some((AVAILABILITY_TOPIC, OFFLINE)),
            keep_alive: KEEP_ALIVE,
        };
        Mqtt::open(stream, opening).await
    };
    timeout(PATIENCE, opening)
        .await
        .map_err(|_| MqttError::TimedOut)?
}

async fn connect(broker: &Broker) -> Result<Box<dyn Stream>, MqttError> {
    let address = &broker.address;
    let tcp = TcpStream::connect((address.host.as_str(), address.port)).await?;
    if !address.tls {
        return Ok(Box::new(tcp));
    }
    let tls = |error: openssl::error::ErrorStack| io::Error::other(error);
    let connector = SslConnector::builder(SslMethod::tls_client()).map_err(tls)?;
    let session = connector.build().configure().map_err(tls)?;
    let session = session.into_ssl(&address.host).map_err(tls)?;
    let mut stream = SslStream::new(session, tcp).map_err(tls)?;
    let shaking_hands = Pin::new(&mut stream).connect().await;
    shaking_hands.map_err(|error| error.into_io_error().unwrap_or_else(io::Error::other))?;
    Ok(Box::new(stream))
}
