//! Handing one message to the mail server.
//!
//! lettre speaks the protocol. It is told each step here, because only the step says what a
//! refusal means: its own errors don't tell a refused sender from a refused recipient.

use std::fmt::Display;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use lettre::Address;
use lettre::transport::smtp::Error;
use lettre::transport::smtp::client::{AsyncSmtpConnection, AsyncTokioStream, TlsParameters};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::{ClientId, Extension, MailBodyParameter, MailParameter};
use lettre::transport::smtp::response::Response;
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;
use openssl::ssl::{SslConnector, SslMethod};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;
use tokio_openssl::SslStream;

use super::sender::MailError;
use super::settings::{MailServer, Security};

const REFUSED_LOGIN: &str = "The mail server refused the user name or password.";
const UNREACHABLE: &str = "Can't reach the mail server. Check the host and port.";
const TIMED_OUT: &str = "The mail server didn't answer in time.";
const NO_STARTTLS: &str = "The mail server doesn't offer STARTTLS. Try tls or none.";
const NO_LOGIN: &str = "The mail server doesn't accept a login on this connection.";
const TLS_FAILED: &str = "Couldn't make a secure connection to the mail server.";
const REFUSED_FROM: &str = "The mail server refused the from address.";
const REFUSED_TO: &str = "The mail server refused the recipient's address.";
const DISCONNECTED: &str = "The mail server closed the connection.";

/// How long to wait for each answer.
const PATIENCE: Duration = Duration::from_secs(15);
/// The message goes out in one step, with its photos.
const PATIENCE_FOR_THE_MESSAGE: Duration = Duration::from_secs(30);
/// For the goodbye, whose answer changes nothing.
const PATIENCE_AT_THE_END: Duration = Duration::from_secs(1);

pub async fn send(
    server: &MailServer,
    from: &str,
    to: &str,
    message: &[u8],
) -> Result<(), MailError> {
    let tcp = connect(server).await?;
    let me = own_name(&tcp);
    let stream: Box<dyn AsyncTokioStream> = if server.security == Security::Tls {
        Box::new(encrypt(&server.host, tcp).await?)
    } else {
        Box::new(tcp)
    };
    let hello = AsyncSmtpConnection::connect_with_transport(stream, &me);
    let mut smtp = answer(PATIENCE, hello).await.map_err(Refusal::other)?;
    let sent = deliver(&mut smtp, server, &me, from, to, message).await;
    // Nothing to do if this fails: the email was taken, or it wasn't.
    let _ = timeout(PATIENCE_AT_THE_END, smtp.abort()).await;
    sent
}

/// Try each of the host's addresses.
async fn connect(server: &MailServer) -> Result<TcpStream, MailError> {
    let addresses = lookup_host((server.host.as_str(), server.port)).await;
    let mut why = UNREACHABLE;
    for address in addresses.map_err(|_| MailError::new(UNREACHABLE))? {
        why = match timeout(PATIENCE, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(_)) => UNREACHABLE,
            Err(_) => TIMED_OUT,
        };
    }
    Err(MailError::new(why))
}

/// What to say hello as: this machine's full name, or its address.
fn own_name(tcp: &TcpStream) -> ClientId {
    let name = nix::unistd::gethostname().ok();
    let name = name.and_then(|name| name.into_string().ok());
    if let Some(name) = name.filter(|name| name.contains('.')) {
        return ClientId::Domain(name);
    }
    match tcp.local_addr() {
        Ok(SocketAddr::V6(address)) => ClientId::Ipv6(*address.ip()),
        Ok(SocketAddr::V4(address)) => ClientId::Ipv4(*address.ip()),
        Err(_) => ClientId::Domain("localhost".to_owned()),
    }
}

/// Encrypt the connection. The certificate must be one that this machine trusts, for this host.
async fn encrypt(host: &str, tcp: TcpStream) -> Result<Encrypted, MailError> {
    let failed = |_: ErrorStack| MailError::new(TLS_FAILED);
    let connector = SslConnector::builder(SslMethod::tls_client()).map_err(failed)?;
    let ssl = connector.build().configure().map_err(failed)?;
    let ssl = ssl.into_ssl(host).map_err(failed)?;
    let mut stream = SslStream::new(ssl, tcp).map_err(failed)?;
    match timeout(PATIENCE, Pin::new(&mut stream).connect()).await {
        Ok(Ok(())) => Ok(Encrypted(stream)),
        Ok(Err(_)) => Err(MailError::new(TLS_FAILED)),
        Err(_) => Err(MailError::new(TIMED_OUT)),
    }
}

async fn deliver(
    smtp: &mut AsyncSmtpConnection,
    server: &MailServer,
    me: &ClientId,
    from: &str,
    to: &str,
    message: &[u8],
) -> Result<(), MailError> {
    if server.security == Security::StartTls {
        start_tls(smtp, &server.host, me).await?;
    }
    if let Some(user) = &server.user {
        let password = server.password.as_deref().unwrap_or_default();
        log_in(smtp, me, user, password).await?;
    }
    let mut parameters = Vec::new();
    if !(from.is_ascii() && to.is_ascii()) {
        if !smtp.server_info().supports_feature(Extension::SmtpUtfEight) {
            return Err(MailError::new(NO_LOGIN));
        }
        parameters.push(MailParameter::Body(MailBodyParameter::EightBitMime));
        parameters.push(MailParameter::SmtpUtfEight);
    }
    let mail = Mail::new(Some(as_it_is(from)), parameters);
    say(smtp, mail)
        .await
        .map_err(|why| why.meaning(REFUSED_FROM))?;
    let recipient = Rcpt::new(as_it_is(to), Vec::new());
    let taken = say(smtp, recipient).await;
    taken.map_err(|why| why.meaning(REFUSED_TO))?;
    let ready = say(smtp, Data).await.map_err(Refusal::other)?;
    if !ready.has_code(354) {
        return Err(Refusal::Answered(ready.code().to_string()).other());
    }
    let taken = answer(PATIENCE_FOR_THE_MESSAGE, smtp.message(message)).await;
    taken.map(|_| ()).map_err(Refusal::other)
}

/// The address, also in a form that lettre doesn't take. Its form was checked when it was saved:
/// it has no spaces or line breaks.
fn as_it_is(address: &str) -> Address {
    let (name, domain) = address.rsplit_once('@').unwrap_or((address, ""));
    Address::new_dangerous(name, domain)
}

async fn start_tls(
    smtp: &mut AsyncSmtpConnection,
    host: &str,
    me: &ClientId,
) -> Result<(), MailError> {
    if !smtp.can_starttls() {
        return Err(MailError::new(NO_STARTTLS));
    }
    let parameters = TlsParameters::new(host.to_owned());
    let parameters = parameters.map_err(|_| MailError::new(TLS_FAILED))?;
    match timeout(PATIENCE, smtp.starttls(parameters, me)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) if error.status().is_some() => Err(Refusal::from(error).other()),
        Ok(Err(_)) => Err(MailError::new(TLS_FAILED)),
        Err(_) => Err(MailError::new(TIMED_OUT)),
    }
}

/// Log in, in each way that the mail server offers until it takes one. The one that doesn't
/// show it the password comes first. lettre doesn't know that one, so it isn't asked to log in.
async fn log_in(
    smtp: &mut AsyncSmtpConnection,
    me: &ClientId,
    user: &str,
    password: &str,
) -> Result<(), MailError> {
    let hello = say(smtp, format!("EHLO {me}\r\n")).await;
    let hello = hello.map_err(Refusal::other)?;
    let offered: Vec<String> = hello
        .message()
        .map(str::to_uppercase)
        .filter_map(|line| line.strip_prefix("AUTH").map(str::to_owned))
        .flat_map(|ways| {
            ways.split([' ', '='])
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    let mut refusal = NO_LOGIN;
    for way in ["CRAM-MD5", "PLAIN", "LOGIN"] {
        if !offered.iter().any(|offered| offered == way) {
            continue;
        }
        let answered = match way {
            "CRAM-MD5" => log_in_with_a_challenge(smtp, user, password).await,
            "PLAIN" => {
                let login = BASE64_STANDARD.encode(format!("\0{user}\0{password}"));
                say(smtp, format!("AUTH PLAIN {login}\r\n")).await
            }
            _ => log_in_in_two_steps(smtp, user, password).await,
        };
        match answered {
            Ok(answer) if answer.has_code(235) => return Ok(()),
            Err(Refusal::Gone) => return Err(Refusal::Gone.other()),
            _ => refusal = REFUSED_LOGIN,
        }
    }
    Err(MailError::new(refusal))
}

/// The password only signs a text that the mail server made up (RFC 2195).
async fn log_in_with_a_challenge(
    smtp: &mut AsyncSmtpConnection,
    user: &str,
    password: &str,
) -> Result<Response, Refusal> {
    let challenge = say(smtp, "AUTH CRAM-MD5\r\n").await?;
    let challenge = challenge.first_word().unwrap_or_default();
    let challenge = BASE64_STANDARD.decode(challenge).unwrap_or_default();
    let signature = signature(password, &challenge).unwrap_or_default();
    let signature: String = signature.iter().map(|byte| format!("{byte:02x}")).collect();
    let login = BASE64_STANDARD.encode(format!("{user} {signature}"));
    say(smtp, format!("{login}\r\n")).await
}

fn signature(password: &str, challenge: &[u8]) -> Result<Vec<u8>, ErrorStack> {
    let key = PKey::hmac(password.as_bytes())?;
    Signer::new(MessageDigest::md5(), &key)?.sign_oneshot_to_vec(challenge)
}

async fn log_in_in_two_steps(
    smtp: &mut AsyncSmtpConnection,
    user: &str,
    password: &str,
) -> Result<Response, Refusal> {
    say(smtp, "AUTH LOGIN\r\n").await?;
    say(smtp, format!("{}\r\n", BASE64_STANDARD.encode(user))).await?;
    say(smtp, format!("{}\r\n", BASE64_STANDARD.encode(password))).await
}

// --- One step ----------------------------------------------------------------------------------

/// Why a step failed.
enum Refusal {
    /// The mail server refused it, with this code.
    Answered(String),
    /// It closed the connection, or said nothing that makes sense, or nothing in time.
    Gone,
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        let code = error.status().map(|code| code.to_string());
        code.map_or(Self::Gone, Self::Answered)
    }
}

impl Refusal {
    /// `why` is what it means if the mail server refused this step.
    fn meaning(self, why: &'static str) -> MailError {
        match self {
            Self::Answered(_) => MailError::new(why),
            Self::Gone => MailError::new(DISCONNECTED),
        }
    }

    fn other(self) -> MailError {
        match self {
            Self::Answered(code) => {
                MailError::new(format!("The mail server answered with an error ({code})."))
            }
            Self::Gone => MailError::new(DISCONNECTED),
        }
    }
}

async fn say(smtp: &mut AsyncSmtpConnection, command: impl Display) -> Result<Response, Refusal> {
    answer(PATIENCE, smtp.command(command)).await
}

async fn answer<T>(
    patience: Duration,
    step: impl Future<Output = Result<T, Error>>,
) -> Result<T, Refusal> {
    match timeout(patience, step).await {
        Ok(answer) => answer.map_err(Refusal::from),
        Err(_) => Err(Refusal::Gone),
    }
}

// --- The encrypted connection ------------------------------------------------------------------

/// A connection that was encrypted from the start, in the form that lettre takes.
#[derive(Debug)]
struct Encrypted(SslStream<TcpStream>);

impl AsyncTokioStream for Encrypted {
    fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.0.get_ref().peer_addr()
    }
}

impl AsyncRead for Encrypted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(context, buffer)
    }
}

impl AsyncWrite for Encrypted {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(context)
    }
}
