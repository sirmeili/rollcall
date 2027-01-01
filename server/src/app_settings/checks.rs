//! What each setting takes. Every check gives the value to store, or a sentence about what the
//! setting takes, without the value.

use std::net::Ipv6Addr;

use openssl::pkey::{PKey, Private};
use openssl::rsa::Rsa;

use crate::dates::is_time_zone;
use crate::decoder::read_salt;
use crate::home_assistant::address::{api_address, broker_address};
use crate::json::{self, Json};
use crate::mail;
use crate::numbers::whole_number;

type Checked = Result<String, &'static str>;

fn taken_if(is_right: bool, value: &str, rule: &'static str) -> Checked {
    is_right.then(|| value.to_owned()).ok_or(rule)
}

/// A length in this range, and only letters, digits and `others`.
fn is_word(text: &str, least: usize, most: usize, others: &str) -> bool {
    (least..=most).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || others.contains(c))
}

fn are_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Without a point, which a whole number may have in the environment.
fn number(text: &str) -> Option<i64> {
    whole_number(text).filter(|_| !text.contains('.'))
}

pub fn anything(value: &str) -> Checked {
    Ok(value.to_owned())
}

pub fn time_zone(value: &str) -> Checked {
    let rule = "use a time zone name such as America/New_York or UTC";
    taken_if(is_time_zone(value), value, rule)
}

pub fn session_days(value: &str) -> Checked {
    let days = number(value).ok_or("use a whole number of days")?;
    taken_if(
        (1..=365).contains(&days),
        &days.to_string(),
        "use 1 to 365 days",
    )
}

/// An ISO 4217 code. Prices are only shown with it, never converted.
pub fn currency(value: &str) -> Checked {
    let is_code = value.len() == 3 && value.bytes().all(|byte| byte.is_ascii_alphabetic());
    let rule = "use a three-letter currency code such as USD or EUR";
    taken_if(is_code, &value.to_uppercase(), rule)
}

pub fn tag_key_constant(value: &str) -> Checked {
    let rule = "use hex: an even number of digits, at most 128";
    taken_if(read_salt(value).is_some(), &value.to_uppercase(), rule)
}

pub fn access_id(value: &str) -> Checked {
    let id = value.strip_suffix(".access");
    let rule = "use the service token's Client ID from Cloudflare, ending in .access";
    taken_if(id.is_some_and(|id| is_word(id, 16, 64, "")), value, rule)
}

/// Since August 2026 a secret starts with `cfast_`. The older ones still work.
pub fn access_secret(value: &str) -> Checked {
    let is_secret = match value.strip_prefix("cfast_") {
        Some(rest) => is_word(rest, 48, 48, ""),
        None => is_word(value, 32, 128, ""),
    };
    let rule = "use the service token's Client Secret from Cloudflare";
    taken_if(is_secret, value, rule)
}

pub fn catalog_sync(value: &str) -> Checked {
    let is_known = ["off", "daily", "weekly"].contains(&value);
    taken_if(is_known, value, "use off, daily or weekly")
}

/// A color difference (ΔE), stored with at most six digits and without zeros at the end.
pub fn cutoff(value: &str) -> Checked {
    let cutoff = decimal(value).filter(|cutoff| (0.5..=50.0).contains(cutoff));
    let cutoff = cutoff.ok_or("use a number from 0.5 to 50")?;
    let decimals = match cutoff {
        10.0.. => 4,
        1.0.. => 5,
        _ => 6,
    };
    let text = format!("{cutoff:.decimals$}");
    Ok(text.trim_end_matches('0').trim_end_matches('.').to_owned())
}

/// A number, which may have single underscores between its digits.
fn decimal(text: &str) -> Option<f64> {
    let is_digit = |part: Option<char>| part.is_some_and(|c| c.is_ascii_digit());
    let parts: Vec<&str> = text.split('_').collect();
    let between_digits = parts
        .windows(2)
        .all(|pair| is_digit(pair[0].chars().next_back()) && is_digit(pair[1].chars().next()));
    parts.concat().parse().ok().filter(|_| between_digits)
}

pub fn store_address(value: &str) -> Checked {
    let rule = "Enter an https address with no path, like https://us.store.bambulab.com";
    https_address(value).ok_or(rule)
}

/// The address the family opens RollCall at, for links in emails.
pub fn public_url(value: &str) -> Checked {
    let rule = "Enter an https address with no path, like https://rollcall.example.com";
    https_address(value).ok_or(rule)
}

/// The address without the slash at its end, if it is `https://`, a host and maybe a port.
fn https_address(value: &str) -> Option<String> {
    let value = value.strip_suffix('/').unwrap_or(value);
    // A browser leaves these out too.
    let address = value.replace(['\t', '\r', '\n'], "");
    let (scheme, rest) = address.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") || rest.contains(['/', '?', '#', '@']) {
        return None;
    }
    let (host, port) = if rest.contains(['[', ']']) {
        let (host, after) = rest.strip_prefix('[')?.split_once(']')?;
        let without_zone = host.split_once('%').map_or(host, |(address, _)| address);
        without_zone.parse::<Ipv6Addr>().ok()?;
        let port = after.strip_prefix(':');
        (host, port.or(after.is_empty().then_some(""))?)
    } else {
        rest.split_once(':').unwrap_or((rest, ""))
    };
    let is_port = port.is_empty() || (are_digits(port) && is_port_number(port.parse().ok()));
    (!host.is_empty() && is_port).then(|| value.to_owned())
}

fn is_port_number(port: Option<i64>) -> bool {
    port.is_some_and(|port| (1..=65535).contains(&port))
}

/// Where Home Assistant's MQTT broker is, as it was given.
pub fn mqtt_url(value: &str) -> Checked {
    broker_address(value).map(|_| value.to_owned())
}

/// Where Home Assistant is, without the slashes at its end.
pub fn ha_url(value: &str) -> Checked {
    api_address(value)
}

/// Up to four parts, each of 1 to 64 letters, digits, `-` and `_`.
pub fn discovery_prefix(value: &str) -> Checked {
    let parts: Vec<&str> = value.split('/').collect();
    let is_prefix = parts.len() <= 4 && parts.iter().all(|part| is_word(part, 1, 64, "-_"));
    let rule = "use letters, digits, - and _, with up to three / between parts";
    taken_if(is_prefix, value, rule)
}

/// A host's name or address, without a port.
pub fn smtp_host(value: &str) -> Checked {
    let in_brackets = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'));
    let is_host = match in_brackets {
        Some(address) => {
            (2..=45).contains(&address.len())
                && address
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || ":.".contains(c))
        }
        None => is_word(value, 1, 253, ".-"),
    };
    let rule = "use the mail server's host name, like smtp.example.com";
    taken_if(is_host, value, rule)
}

pub fn smtp_port(value: &str) -> Checked {
    let port = number(value);
    let text = port.unwrap_or_default().to_string();
    taken_if(is_port_number(port), &text, "use a port from 1 to 65535")
}

pub fn smtp_security(value: &str) -> Checked {
    let is_known = mail::Security::named(value).is_some();
    taken_if(is_known, value, "use starttls, tls or none")
}

/// An email address, which may have a name.
pub fn smtp_from(value: &str) -> Checked {
    let rule = "use an address like rollcall@example.com or RollCall <rollcall@example.com>";
    taken_if(mail::Mailbox::read(value).is_some(), value, rule)
}

pub fn firebase_project(value: &str) -> Checked {
    let is_project = (6..=30).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && !value.ends_with('-');
    let rule = "use the Firebase project ID, like rollcall-12345";
    taken_if(is_project, value, rule)
}

/// Such as `1:1234:android:abcd`.
pub fn firebase_app(value: &str) -> Checked {
    let is_app = match value.split(':').collect::<Vec<_>>()[..] {
        ["1", number, "android", hash] => {
            are_digits(number)
                && number.len() <= 20
                && (1..=64).contains(&hash.len())
                && hash
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        }
        _ => false,
    };
    let rule = "use the Android app's App ID from Firebase, like 1:1234:android:abcd";
    taken_if(is_app, value, rule)
}

pub fn firebase_api_key(value: &str) -> Checked {
    let rule = "use the Web API key from Firebase";
    taken_if(is_word(value, 20, 100, "_-"), value, rule)
}

pub fn firebase_sender(value: &str) -> Checked {
    let is_sender = are_digits(value) && value.len() <= 20;
    let rule = "use the sender ID from Firebase: digits only";
    taken_if(is_sender, value, rule)
}

/// The JSON file with a service account's key, which Firebase's console downloads.
pub fn firebase_key_file(value: &str) -> Checked {
    let rule = "use the service-account key file from Firebase, as JSON";
    taken_if(service_account(value).is_some(), value, rule)
}

/// The email address and the key in a service account's key file. None if it isn't one.
pub fn service_account(text: &str) -> Option<(String, Rsa<Private>)> {
    let Json::Object(fields) = json::parse(text.as_bytes()).ok()? else {
        return None;
    };
    let text = |name: &str| match fields.iter().find(|(known, _)| known == name) {
        Some((_, Json::Text(text))) => Some(text.as_str()),
        _ => None,
    };
    let (kind, email) = (text("type")?, text("client_email")?);
    // Without a password: OpenSSL would ask for one at the terminal.
    let no_password = |_: &mut [u8]| Ok(0);
    let key = PKey::private_key_from_pem_callback(text("private_key")?.as_bytes(), no_password);
    let key = key.ok()?.rsa().ok()?;
    (kind == "service_account" && !email.is_empty()).then(|| (email.to_owned(), key))
}
