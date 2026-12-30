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
//! It speaks as much SMTP as sending needs, without encryption: SMTP_SECURITY is `none`.
//! It runs on its own threads, so it also answers while a test waits without `await`.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use mail_parser::{Message, MessageParser};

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
}

/// What the mail server says as it refuses. The server must never repeat it.
pub const REFUSAL: &str = "the mail server's own words";

#[derive(Default)]
struct State {
    emails: Vec<Email>,
    connections: usize,
    refusing: Option<(Refuse, usize)>,
}

pub struct FakeMail {
    port: String,
    state: Arc<Mutex<State>>,
}

impl FakeMail {
    /// Start it on a free port. It runs until the test's process ends.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let state = Arc::<Mutex<State>>::default();
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let state = shared.clone();
                // An error is the server leaving early, which its own answer shows.
                thread::spawn(move || stream.and_then(|stream| talk(&stream, &state)));
            }
        });
        Self { port, state }
    }

    /// The settings that make a server send its email here.
    pub fn settings(&self) -> Vec<(&str, &str)> {
        vec![
            ("SMTP_HOST", "127.0.0.1"),
            ("SMTP_PORT", &self.port),
            ("SMTP_SECURITY", "none"),
            ("SMTP_USER", USER),
            ("SMTP_PASSWORD", PASSWORD),
            ("SMTP_FROM", FROM),
        ]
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

/// One connection, on which the server sends an email.
fn talk(stream: &TcpStream, state: &Mutex<State>) -> io::Result<()> {
    let refuse = next_refusal(&mut state.lock().unwrap());
    let mut lines = BufReader::new(stream);
    let say = |line: &str| {
        let mut stream = stream;
        stream.write_all(format!("{line}\r\n").as_bytes())
    };
    let answer = |step: Refuse, code: u16, yes: &str| match refuse {
        Some(refused) if refused == step => say(&format!("{code} {REFUSAL}")),
        _ => say(yes),
    };
    let (mut login, mut from, mut to) = (None, String::new(), Vec::new());

    say("220 fake ESMTP")?;
    while let Some(line) = next_line(&mut lines)? {
        let command = line.split([' ', ':']).next().unwrap_or_default();
        match command.to_uppercase().as_str() {
            "EHLO" => say("250-fake\r\n250-AUTH PLAIN\r\n250 SMTPUTF8")?,
            "AUTH" => {
                login = Some(plain_login(&line));
                answer(Refuse::Login, 535, "235 welcome")?;
            }
            "MAIL" if refuse == Some(Refuse::HangUp) => return Ok(()),
            "MAIL" => {
                (from, to) = (address(&line), Vec::new());
                answer(Refuse::Sender, 550, "250 ok")?;
            }
            "RCPT" => {
                to.push(address(&line));
                answer(Refuse::Recipient, 550, "250 ok")?;
            }
            "DATA" => {
                say("354 go ahead")?;
                let raw = read_email(&mut lines)?;
                if refuse != Some(Refuse::Email) {
                    // Recorded before the answer, so it is there once the server says so.
                    state.lock().unwrap().emails.push(Email {
                        from: from.clone(),
                        to: to.clone(),
                        login: login.clone(),
                        raw,
                    });
                }
                answer(Refuse::Email, 554, "250 queued")?;
            }
            "QUIT" => return say("221 bye"),
            "RSET" | "NOOP" => say("250 ok")?,
            _ => say("502 the fake doesn't know this command")?,
        }
    }
    Ok(())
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

/// The user name and password in `AUTH PLAIN <base64>`, which holds them after zero bytes.
fn plain_login(line: &str) -> (String, String) {
    let encoded = line.split(' ').nth(2).unwrap();
    let text = String::from_utf8(BASE64_STANDARD.decode(encoded).unwrap()).unwrap();
    let mut parts = text.split('\0').skip(1).map(str::to_owned);
    (parts.next().unwrap(), parts.next().unwrap())
}
