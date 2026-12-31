//! A mail server on this machine, for the server to send its email to. It records each email
//! and the login it was sent with, and can be told to refuse one.
//!
//! ```ignore
//! let mail = FakeMail::start();
//! let server = Server::start_with(&mail.settings());
//! // ... something that sends an email ...
//! let [email] = mail.wait_for().await;
//! assert_eq!(email.to, ["sam@example.com"]);
//! ```
//!
//! It speaks as much SMTP as sending needs. `start_with` makes one that encrypts, or that offers
//! other logins. It runs on its own threads, so it also answers while a test waits without
//! `await`.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use mail_parser::{Message, MessageParser};
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;
use openssl::ssl::SslAcceptor;
use tempfile::TempDir;

use super::certificate::own_certificate;
use super::waiting::wait_until;

/// What it logs in with, and who it is from, unless a test changes those settings.
pub const USER: &str = "rollcall";
pub const PASSWORD: &str = "smtp-password-value-1234";
pub const FROM: &str = "RollCall <rollcall@example.com>";

/// An email as the mail server received it.
#[derive(Clone, Debug)]
pub struct Email {
    /// The addresses it was sent from and to, which SMTP gives apart from the headers.
    pub from: String,
    pub to: Vec<String>,
    /// The user name and password given before it.
    pub login: Option<(String, String)>,
    /// Whether the connection was encrypted.
    pub encrypted: bool,
    /// The headers and the body, as sent.
    pub raw: String,
}

impl Email {
    /// Everything in it, such as its attachments.
    pub fn message(&self) -> Message<'_> {
        MessageParser::default().parse(&self.raw).unwrap()
    }

    pub fn subject(&self) -> String {
        self.message().subject().unwrap().to_owned()
    }

    /// The plain text version.
    pub fn text(&self) -> String {
        self.message().body_text(0).unwrap().into_owned()
    }

    pub fn html(&self) -> String {
        self.message().body_html(0).unwrap().into_owned()
    }
}

/// Where the mail server says no.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refuse {
    Login,
    Sender,
    Recipient,
    /// The email itself, once it has all been sent.
    Email,
    /// Nothing is said: the connection is closed as soon as an email starts.
    HangUp,
    /// The connection stays open, but nothing is ever said.
    Silence,
}

/// How the connection is encrypted, as SMTP_SECURITY names it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Security {
    None,
    StartTls,
    Tls,
}

impl Security {
    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::StartTls => "starttls",
            Self::Tls => "tls",
        }
    }
}

/// What the mail server says as it refuses. The server must never repeat it.
pub const REFUSAL: &str = "the mail server's own words";

const CHALLENGE: &str = "<1896.697170952@fake>";
/// The password of a login that didn't show it.
pub const SIGNED: &str = "(only signed with)";

/// What every connection is answered with.
struct Offer {
    security: Security,
    /// The lines about it in the answer to EHLO, such as `AUTH PLAIN`.
    logins: &'static str,
    acceptor: SslAcceptor,
}

#[derive(Default)]
struct State {
    emails: Vec<Email>,
    connections: usize,
    refusing: Option<(Refuse, usize)>,
}

pub struct FakeMail {
    port: String,
    security: Security,
    /// Its certificate's file, and the folder it is in.
    certificate: String,
    _folder: TempDir,
    state: Arc<Mutex<State>>,
}

impl FakeMail {
    /// Start it on a free port. It runs until the test's process ends.
    pub fn start() -> Self {
        Self::start_with(Security::None, "AUTH PLAIN")
    }

    /// The same, encrypted in this way, and offering these logins. Without any, it is empty.
    pub fn start_with(security: Security, logins: &'static str) -> Self {
        let (certificate, acceptor) = own_certificate();
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("certificate.pem");
        std::fs::write(&file, certificate.to_pem().unwrap()).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let state = Arc::<Mutex<State>>::default();
        let shared = state.clone();
        let offer = Arc::new(Offer {
            security,
            logins,
            acceptor,
        });
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (state, offer) = (shared.clone(), offer.clone());
                // An error is the server leaving early, which its own answer shows.
                thread::spawn(move || stream.and_then(|stream| talk(stream, &offer, &state)));
            }
        });
        Self {
            port,
            security,
            certificate: file.to_str().unwrap().to_owned(),
            _folder: folder,
            state,
        }
    }

    /// The settings that make a server send its email here.
    pub fn settings(&self) -> Vec<(&str, &str)> {
        vec![
            ("SMTP_HOST", "127.0.0.1"),
            ("SMTP_PORT", &self.port),
            ("SMTP_SECURITY", self.security.name()),
            ("SMTP_USER", USER),
            ("SMTP_PASSWORD", PASSWORD),
            ("SMTP_FROM", FROM),
        ]
    }

    /// The setting that makes a program trust its certificate, as it does a real one's.
    pub fn trust(&self) -> (&str, &str) {
        ("SSL_CERT_FILE", &self.certificate)
    }

    /// Refuse the next `times` connections in this way.
    pub fn refuse(&self, how: Refuse, times: usize) {
        self.state.lock().unwrap().refusing = Some((how, times));
    }

    /// How often the server has connected, to send an email or fail to.
    pub fn attempts(&self) -> usize {
        self.state.lock().unwrap().connections
    }

    /// Every email received so far, oldest first.
    pub fn emails(&self) -> Vec<Email> {
        self.state.lock().unwrap().emails.clone()
    }

    /// Wait for emails sent in the background, until there have been exactly `COUNT` in all.
    pub async fn wait_for<const COUNT: usize>(&self) -> [Email; COUNT] {
        wait_until("the emails", || self.emails().len() >= COUNT).await;
        self.emails()
            .try_into()
            .unwrap_or_else(|emails| panic!("expected {COUNT} emails, not {emails:?}"))
    }
}

/// A connection, encrypted or not.
trait Stream: Read + Write {}

impl<T: Read + Write> Stream for T {}

/// The connection as it is once it is encrypted.
fn encrypted(offer: &Offer, stream: &TcpStream) -> io::Result<BufReader<Box<dyn Stream>>> {
    let stream = offer.acceptor.accept(stream.try_clone()?);
    Ok(BufReader::new(Box::new(stream.map_err(io::Error::other)?)))
}

/// One connection, on which the server sends an email.
fn talk(tcp: TcpStream, offer: &Offer, state: &Mutex<State>) -> io::Result<()> {
    let refuse = next_refusal(&mut state.lock().unwrap());
    if refuse == Some(Refuse::Silence) {
        // Until the server gives up.
        return io::copy(&mut &tcp, &mut io::sink()).map(|_| ());
    }
    let mut is_encrypted = offer.security == Security::Tls;
    let mut stream: BufReader<Box<dyn Stream>> = if is_encrypted {
        encrypted(offer, &tcp)?
    } else {
        BufReader::new(Box::new(tcp.try_clone()?))
    };
    let answer = |step: Refuse, code: u16, yes: &str| match refuse {
        Some(refused) if refused == step => format!("{code} {REFUSAL}"),
        _ => yes.to_owned(),
    };
    let (mut login, mut from, mut to) = (None, String::new(), Vec::new());

    say(&mut stream, "220 fake ESMTP")?;
    while let Some(line) = next_line(&mut stream)? {
        let command = line.split([' ', ':']).next().unwrap_or_default();
        let reply = match command.to_uppercase().as_str() {
            "EHLO" => {
                let mut lines = vec!["250-fake"];
                if offer.security == Security::StartTls && !is_encrypted {
                    lines.push("250-STARTTLS");
                }
                let logins = format!("250-{}", offer.logins);
                if !offer.logins.is_empty() {
                    lines.push(&logins);
                }
                lines.push("250-8BITMIME");
                lines.push("250 SMTPUTF8");
                lines.join("\r\n")
            }
            "STARTTLS" => {
                say(&mut stream, "220 go ahead")?;
                stream = encrypted(offer, &tcp)?;
                is_encrypted = true;
                continue;
            }
            "AUTH" => {
                login = Some(read_login(&line, &mut stream)?);
                answer(Refuse::Login, 535, "235 welcome")
            }
            "MAIL" if refuse == Some(Refuse::HangUp) => return Ok(()),
            "MAIL" => {
                (from, to) = (address(&line), Vec::new());
                answer(Refuse::Sender, 550, "250 ok")
            }
            "RCPT" => {
                to.push(address(&line));
                answer(Refuse::Recipient, 550, "250 ok")
            }
            "DATA" => {
                say(&mut stream, "354 go ahead")?;
                let raw = read_email(&mut stream)?;
                if refuse != Some(Refuse::Email) {
                    // Recorded before the answer, so it is there once the server says so.
                    state.lock().unwrap().emails.push(Email {
                        from: from.clone(),
                        to: to.clone(),
                        login: login.clone(),
                        encrypted: is_encrypted,
                        raw,
                    });
                }
                answer(Refuse::Email, 554, "250 queued")
            }
            "QUIT" => return say(&mut stream, "221 bye"),
            "RSET" | "NOOP" => "250 ok".to_owned(),
            _ => "502 the fake doesn't know this command".to_owned(),
        };
        say(&mut stream, &reply)?;
    }
    Ok(())
}

fn say(stream: &mut BufReader<Box<dyn Stream>>, line: &str) -> io::Result<()> {
    let stream = stream.get_mut();
    stream.write_all(format!("{line}\r\n").as_bytes())?;
    stream.flush()
}

fn next_refusal(state: &mut State) -> Option<Refuse> {
    state.connections += 1;
    let (how, left) = state.refusing.take()?;
    if left == 0 {
        return None;
    }
    state.refusing = Some((how, left - 1));
    Some(how)
}

/// The next line without its ending, or None once the server has closed the connection.
fn next_line(lines: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = String::new();
    let read = lines.read_line(&mut line)?;
    Ok((read > 0).then(|| line.trim_end_matches(['\r', '\n']).to_owned()))
}

/// Up to the line with only a dot. A line that starts with a dot is sent with one more.
fn read_email(lines: &mut impl BufRead) -> io::Result<String> {
    let mut email = String::new();
    loop {
        let Some(line) = next_line(lines)? else {
            return Err(io::ErrorKind::UnexpectedEof.into());
        };
        if line == "." {
            return Ok(email);
        }
        email.push_str(line.strip_prefix('.').unwrap_or(&line));
        email.push_str("\r\n");
    }
}

/// The address in `MAIL FROM:<sam@example.com> SIZE=10`.
fn address(line: &str) -> String {
    let (_, rest) = line.split_once('<').unwrap();
    let (address, _) = rest.split_once('>').unwrap();
    address.to_owned()
}

/// The user name and password: in `AUTH PLAIN <base64>`, after zero bytes, or each asked for
/// after `AUTH LOGIN`. After `AUTH CRAM-MD5` the password only signs a text (RFC 2195), so it is
/// `SIGNED` if it was the right one.
fn read_login(line: &str, stream: &mut BufReader<Box<dyn Stream>>) -> io::Result<(String, String)> {
    let decode = |text: &str| String::from_utf8(BASE64_STANDARD.decode(text).unwrap()).unwrap();
    let mut words = line.split(' ').skip(1);
    let way = words.next().unwrap();
    if way == "CRAM-MD5" {
        say(
            stream,
            &format!("334 {}", BASE64_STANDARD.encode(CHALLENGE)),
        )?;
        let answer = decode(&next_line(stream)?.unwrap_or_default());
        let (user, signature) = answer.split_once(' ').unwrap();
        let key = PKey::hmac(PASSWORD.as_bytes()).unwrap();
        let mut signer = Signer::new(MessageDigest::md5(), &key).unwrap();
        let right = signer.sign_oneshot_to_vec(CHALLENGE.as_bytes()).unwrap();
        let right: String = right.iter().map(|byte| format!("{byte:02x}")).collect();
        let password = if signature == right { SIGNED } else { "wrong" };
        return Ok((user.to_owned(), password.to_owned()));
    }
    if way == "PLAIN" {
        let text = decode(words.next().unwrap());
        let mut parts = text.split('\0').skip(1).map(str::to_owned);
        return Ok((parts.next().unwrap(), parts.next().unwrap()));
    }
    let mut ask = |what: &str| -> io::Result<String> {
        say(stream, &format!("334 {}", BASE64_STANDARD.encode(what)))?;
        Ok(decode(&next_line(stream)?.unwrap_or_default()))
    };
    // Python sends the name with the command.
    let user = match words.next() {
        Some(user) => decode(user),
        None => ask("Username:")?,
    };
    Ok((user, ask("Password:")?))
}
