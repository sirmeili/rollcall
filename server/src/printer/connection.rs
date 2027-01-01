//! A connection to a printer, whose TLS certificate is pinned the first time it is seen.
//!
//! A printer, or an MQTT proxy in front of one, has a certificate that no authority signed. So
//! its SHA-256 fingerprint is remembered, and from then on only that certificate is accepted.
//! The check comes before the login is sent, so the access code never goes to anyone else
//! (ADR-0012).
//!
//! OpenSSL is used because it accepts any certificate that a printer may have; a stricter library
//! would refuse some for how they are written, though their fingerprint is right.

use std::fmt::{self, Display};
use std::io;
use std::pin::Pin;
use std::time::Duration;

use openssl::hash::MessageDigest;
use openssl::ssl::{SslConnector, SslMethod, SslVerifyMode, SslVersion};
use serde::Deserialize;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_openssl::SslStream;

use crate::decoder::to_hex;
use crate::mqtt::{Login, Mqtt, MqttError};
use crate::random;

/// Every Bambu printer's user name. The access code is the password.
pub const USER: &str = "bblp";
/// Asks for a full report. P1 printers otherwise report only what changed.
pub const PUSHALL: &str =
    r#"{"pushing": {"sequence_id": "0", "command": "pushall", "version": 1, "push_target": 1}}"#;
/// A longer report is ignored.
pub const LONGEST_REPORT: usize = 1_000_000;

const PATIENCE: Duration = Duration::from_secs(10);

pub type Connection = Mqtt<SslStream<TcpStream>>;

/// Where a printer is, and how to log in. It has no `Debug`, so the access code can't be logged
/// by mistake.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Printer {
    pub name: String,
    pub host: String,
    #[serde(default = "default_port", deserialize_with = "port")]
    pub port: u16,
    /// The printer's serial, or the alias a proxy uses in its topics.
    pub serial: String,
    pub access_code: String,
}

fn default_port() -> u16 {
    8883
}

/// A whole number, also as a text or with a point, as Python's Pydantic reads one.
fn port<'de, D: serde::Deserializer<'de>>(given: D) -> Result<u16, D::Error> {
    let value = serde_json::Value::deserialize(given)?;
    let number = match &value {
        serde_json::Value::Bool(flag) => Some(i64::from(*flag)),
        serde_json::Value::Number(number) => number.as_i64().or_else(|| {
            let number = number.as_f64()?;
            (number.fract() == 0.0 && number.abs() < 1e15).then_some(number as i64)
        }),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    };
    let port = number.and_then(|number| u16::try_from(number).ok());
    port.ok_or_else(|| serde::de::Error::custom("the port must be a whole number up to 65535"))
}

/// The printers in PRINTERS, which are all usable, each with its own serial. A mistake never
/// repeats a value, which could be an access code.
pub fn printers_in(json: &str) -> Result<Vec<Printer>, String> {
    let printers: Vec<Printer> = serde_json::from_str(json).map_err(|error| {
        let (line, column) = (error.line(), error.column());
        format!("PRINTERS is not a list of printers: line {line}, column {column}")
    })?;
    for (number, printer) in printers.iter().enumerate() {
        if !printer.is_valid() {
            return Err(format!("PRINTERS: printer {} is not usable", number + 1));
        }
        if printers[..number]
            .iter()
            .any(|other| other.serial == printer.serial)
        {
            return Err("PRINTERS: each printer needs its own serial".to_owned());
        }
    }
    Ok(printers)
}

impl Printer {
    /// Whether each value is one that a printer can have.
    pub fn is_valid(&self) -> bool {
        let length = |text: &str, most: usize| (1..=most).contains(&text.chars().count());
        let serial = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        length(&self.name, 100)
            && length(&self.host, 255)
            && self.port > 0
            && length(&self.serial, 32)
            && self.serial.chars().all(serial)
            && length(&self.access_code, 64)
    }

    pub fn report_topic(&self) -> String {
        format!("device/{}/report", self.serial)
    }

    pub fn request_topic(&self) -> String {
        format!("device/{}/request", self.serial)
    }

    /// The fingerprint of the printer's certificate now. Nothing is sent to the printer.
    pub async fn fingerprint(&self) -> Result<String, PrinterError> {
        Ok(fingerprint(&open(&self.host, self.port).await?)?)
    }

    /// Log in, if the printer has the pinned certificate. `client_id` starts with what is
    /// connecting; the rest is made up.
    pub async fn connect(&self, client_id: &str, pin: &str) -> Result<Connection, PrinterError> {
        let stream = open(&self.host, self.port).await?;
        let presented = fingerprint(&stream)?;
        if !presented.eq_ignore_ascii_case(pin) {
            return Err(PrinterError::OtherCertificate(presented));
        }
        Ok(log_in(stream, client_id, &self.access_code).await?)
    }
}

/// Connect without a pin, to a broker on this machine that a test started. Never to a printer.
pub async fn connect_to_test_broker(
    host: &str,
    port: u16,
    client_id: &str,
    access_code: &str,
) -> Result<Connection, PrinterError> {
    Ok(log_in(open(host, port).await?, client_id, access_code).await?)
}

/// Why a printer can't be used. It never holds the access code.
#[derive(Debug)]
pub enum PrinterError {
    Unreachable(io::Error),
    /// Its certificate isn't the pinned one, but has this fingerprint.
    OtherCertificate(String),
    Mqtt(MqttError),
}

impl Display for PrinterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(error) => formatter.write_str(&crate::python::os_error(error)),
            Self::OtherCertificate(_) => {
                formatter.write_str("the printer's certificate does not match the pinned one")
            }
            Self::Mqtt(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for PrinterError {}

impl From<io::Error> for PrinterError {
    fn from(error: io::Error) -> Self {
        Self::Unreachable(error)
    }
}

impl From<MqttError> for PrinterError {
    fn from(error: MqttError) -> Self {
        Self::Mqtt(error)
    }
}

async fn log_in(
    stream: SslStream<TcpStream>,
    client_id: &str,
    access_code: &str,
) -> Result<Connection, MqttError> {
    let random: [u8; 4] = random::bytes().map_err(io::Error::other)?;
    let login = Login {
        client_id: format!("{client_id}-{}", to_hex(&random).to_lowercase()),
        user: USER,
        password: access_code,
    };
    Mqtt::connect(stream, login).await
}

/// Connect with TLS, whatever the certificate is: the caller checks it.
async fn open(host: &str, port: u16) -> io::Result<SslStream<TcpStream>> {
    let mut connector = SslConnector::builder(SslMethod::tls_client())?;
    connector.set_min_proto_version(Some(SslVersion::TLS1_2))?;
    connector.set_verify(SslVerifyMode::NONE);
    let mut session = connector.build().configure()?;
    session.set_verify_hostname(false);
    let session = session.into_ssl(host)?;

    let opening = async {
        let mut stream = SslStream::new(session, TcpStream::connect((host, port)).await?)?;
        let shaking_hands = Pin::new(&mut stream).connect().await;
        shaking_hands.map_err(|error| error.into_io_error().unwrap_or_else(io::Error::other))?;
        Ok(stream)
    };
    let too_late = |_| io::Error::from(io::ErrorKind::TimedOut);
    timeout(PATIENCE, opening).await.map_err(too_late)?
}

/// The SHA-256 fingerprint of the certificate the other side showed, in lower case.
fn fingerprint(stream: &SslStream<TcpStream>) -> io::Result<String> {
    let certificate = stream.ssl().peer_certificate();
    let certificate = certificate.ok_or(io::Error::other("the server sent no certificate"))?;
    let digest = certificate.digest(MessageDigest::sha256())?;
    Ok(to_hex(&digest).to_lowercase())
}
