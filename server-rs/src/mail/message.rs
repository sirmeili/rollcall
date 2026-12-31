//! An email as it is sent: in plain text and in HTML, whose images are inside the message.
//!
//! It is written here, and not by lettre, because that part of lettre needs a crate whose
//! licence isn't in `deny.toml`. Every part is in base64, so no line is too long for a mail
//! server, and none has a letter that an old one can't take.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc2822;

use super::address::{Mailbox, SPECIAL};
use crate::random;

pub struct Email {
    /// An address without a name.
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
    pub images: Vec<InlineImage>,
}

/// A JPEG that the HTML shows with `<img src="cid:{id}">`.
pub struct InlineImage {
    pub id: String,
    pub jpeg: Vec<u8>,
}

/// The longest line of base64 (RFC 2045).
const LINE: usize = 76;
/// The most bytes in one encoded word, which may have 75 characters (RFC 2047).
const WORD: usize = 45;

impl Email {
    /// The whole message. None if a line break would start a header of its own, or there are no
    /// random bytes.
    pub(super) fn message(&self, from: &Mailbox, now: OffsetDateTime) -> Option<Vec<u8>> {
        let ids = self.images.iter().map(|image| &image.id);
        let mut in_headers = [&self.subject, &self.to, &from.name, &from.address]
            .into_iter()
            .chain(ids);
        if in_headers.any(|text| text.contains(['\r', '\n'])) {
            return None;
        }
        let (_, domain) = from.address.rsplit_once('@')?;
        let domain = if domain.is_ascii() {
            domain
        } else {
            "rollcall"
        };
        let headers = [
            format!("From: {}", named(from)),
            format!("To: {}", self.to),
            format!("Subject: {}", words(&self.subject)),
            format!("Date: {}", now.format(&Rfc2822).ok()?),
            format!("Message-ID: <{}@{domain}>", random::token().ok()?),
            "MIME-Version: 1.0".to_owned(),
        ];
        let message = format!("{}\r\n{}", headers.join("\r\n"), self.body()?);
        Some(message.into_bytes())
    }

    fn body(&self) -> Option<String> {
        let text = part("text/plain; charset=utf-8", "", self.text.as_bytes());
        let mut html = part("text/html; charset=utf-8", "", self.html.as_bytes());
        if !self.images.is_empty() {
            let images = self.images.iter().map(|image| {
                let id = &image.id;
                let more = format!("Content-Disposition: inline\r\nContent-ID: <{id}>\r\n");
                part("image/jpeg", &more, &image.jpeg)
            });
            let parts: Vec<String> = std::iter::once(html).chain(images).collect();
            html = several("related", &parts)?;
        }
        several("alternative", &[text, html])
    }
}

/// Some content with its headers.
fn part(content_type: &str, more_headers: &str, content: &[u8]) -> String {
    let content = BASE64_STANDARD.encode(content);
    let mut part = format!(
        "Content-Type: {content_type}\r\n{more_headers}Content-Transfer-Encoding: base64\r\n\r\n"
    );
    for line in content.as_bytes().chunks(LINE) {
        part.extend(line.iter().copied().map(char::from));
        part.push_str("\r\n");
    }
    part
}

/// Several parts as one, with a random text between them that isn't in any.
fn several(kind: &str, parts: &[String]) -> Option<String> {
    let between = random::token().ok()?;
    let parts: String = parts
        .iter()
        .map(|part| format!("--{between}\r\n{part}"))
        .collect();
    Some(format!(
        "Content-Type: multipart/{kind};\r\n boundary=\"{between}\"\r\n\r\n{parts}--{between}--\r\n"
    ))
}

/// The address, with the name of whoever has it if there is one.
fn named(mailbox: &Mailbox) -> String {
    let Mailbox { name, address } = mailbox;
    if name.is_empty() {
        address.clone()
    } else if fits_as_it_is(name) && !name.contains(|it| SPECIAL.contains(it)) {
        format!("{name} <{address}>")
    } else if fits_as_it_is(name) {
        let name = name.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{name}\" <{address}>")
    } else {
        format!("{}\r\n <{address}>", words(name))
    }
}

/// A header's text: as it is, or in encoded words, each on its own line.
fn words(text: &str) -> String {
    if fits_as_it_is(text) {
        return text.to_owned();
    }
    let mut words = vec![String::new()];
    for character in text.chars() {
        if words
            .last()
            .is_some_and(|word| word.len() + character.len_utf8() > WORD)
        {
            words.push(String::new());
        }
        words
            .last_mut()
            .expect("there is always one")
            .push(character);
    }
    let encoded = words.iter().map(|word| BASE64_STANDARD.encode(word));
    let encoded: Vec<String> = encoded.map(|word| format!("=?utf-8?b?{word}?=")).collect();
    encoded.join("\r\n ")
}

/// Whether a text can be in a header without being encoded: short, in plain letters, and not
/// looking as if it were encoded.
fn fits_as_it_is(text: &str) -> bool {
    text.len() <= LINE
        && text.chars().all(|it| it == ' ' || it.is_ascii_graphic())
        && !text.contains("=?")
        && text.trim() == text
}
