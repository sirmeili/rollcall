//! Which headers change on the way through the front door.
//!
//! Everything a client or the Python server sends is passed on, except the headers that describe
//! one connection rather than the message (RFC 9110, section 7.6.1). The front door adds one
//! header of its own: the client's address.

use std::net::SocketAddr;

use axum::http::header::{CONNECTION, HeaderName, TE, TRANSFER_ENCODING, UPGRADE};
use axum::http::{HeaderMap, HeaderValue};

/// Tells the Python server who the client is, which it can't see over the Unix socket. The LAN
/// check depends on it, so a client's own copy must never get through (ADR-0034).
pub const PEER: HeaderName = HeaderName::from_static("x-rollcall-peer");

const CONNECTION_HEADERS: [HeaderName; 6] = [
    CONNECTION,
    TE,
    TRANSFER_ENCODING,
    UPGRADE,
    HeaderName::from_static("keep-alive"),
    HeaderName::from_static("proxy-connection"),
];

/// A request can name more headers to drop in `Connection`, but never these. Without them, a
/// client behind a proxy on the LAN would be taken for the proxy, and so trusted.
const ALWAYS_PASSED_ON: [HeaderName; 2] = [
    HeaderName::from_static("x-forwarded-for"),
    HeaderName::from_static("x-forwarded-proto"),
];

/// Remove the headers that were only for the connection the message came in on.
pub fn remove_connection_headers(headers: &mut HeaderMap) {
    for name in named_in_connection(headers) {
        if !ALWAYS_PASSED_ON.contains(&name) {
            headers.remove(name);
        }
    }
    for name in CONNECTION_HEADERS {
        headers.remove(name);
    }
}

fn named_in_connection(headers: &HeaderMap) -> Vec<HeaderName> {
    headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| name.trim().parse().ok())
        .collect()
}

/// Say who the client is, replacing whatever the request claimed.
pub fn set_peer(headers: &mut HeaderMap, peer: SocketAddr) {
    let value = format!("{} {}", peer.ip(), peer.port());
    let value = HeaderValue::from_str(&value).expect("an address and a port are plain ASCII");
    // `insert` removes every value the name had, in any letter case.
    headers.insert(PEER, value);
}

/// A header's value as text. HTTP doesn't say how to read bytes that aren't ASCII; the Python
/// server takes each as the Latin-1 character with that number.
pub fn latin1(value: &HeaderValue) -> String {
    value
        .as_bytes()
        .iter()
        .map(|byte| char::from(*byte))
        .collect()
}
