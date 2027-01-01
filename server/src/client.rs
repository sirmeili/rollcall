//! Where a request's client is, and whether that is on the LAN (ADR-0006).
//!
//! Behind a reverse proxy, the connection comes from the proxy, and the client's address is in
//! `X-Forwarded-For`. A client can send that header too, so it is believed only from a proxy
//! that is trusted, and read from the right: each proxy adds the address it saw at the end.
//!
//! Release 1.4.0 decided this twice, first in uvicorn and then in RollCall's own code, by rules
//! that differ a little. Both are kept, so a client gets the same answer as it did.

use std::net::{IpAddr, Ipv6Addr};

use axum::http::HeaderMap;
use axum::http::header::HOST;

use crate::headers::latin1;
use crate::networks::{Network, any_contains};
use crate::settings::Settings;

const FORWARDED_FOR: &str = "x-forwarded-for";
const FORWARDED_PROTO: &str = "x-forwarded-proto";

/// Whether the client is on the LAN, where bearer tokens are accepted. `peer` is the address the
/// connection came from.
pub fn is_on_lan(peer: IpAddr, headers: &HeaderMap, settings: &Settings) -> bool {
    address(peer, headers, settings)
        .is_some_and(|address| any_contains(&settings.trusted_networks, address))
}

/// The client's address. None: a proxy said something that isn't an address.
pub fn address(peer: IpAddr, headers: &HeaderMap, settings: &Settings) -> Option<IpAddr> {
    uvicorns_client(peer, headers, &settings.proxies.uvicorn)
        .and_then(|address| rollcalls_client(address, headers, &settings.proxies.rollcall))
}

/// Whom the log names as the client, which is by uvicorn's rule alone.
pub fn sent_from(peer: IpAddr, headers: &HeaderMap, settings: &Settings) -> Option<IpAddr> {
    uvicorns_client(peer, headers, &settings.proxies.uvicorn)
}

/// Whether the client's browser keeps a Secure cookie: it came over HTTPS, or is on this
/// computer. A proxy says which in `X-Forwarded-Proto`, and is believed as for the address.
pub fn keeps_secure_cookies(peer: IpAddr, headers: &HeaderMap, settings: &Settings) -> bool {
    if headers
        .get(HOST)
        .is_some_and(|host| is_this_computer(&latin1(host)))
    {
        return true;
    }
    let sent: Vec<String> = headers
        .get_all(FORWARDED_PROTO)
        .iter()
        .map(latin1)
        .collect();
    let proxies = &settings.proxies;
    let mut is_https = false;
    // uvicorn reads the last of several headers, and only one word.
    if any_contains(&proxies.uvicorn, peer) {
        is_https = sent.last().is_some_and(|scheme| scheme.trim() == "https");
    }
    // RollCall reads the first header, and in it the last word: the one its own proxy added.
    let client = uvicorns_client(peer, headers, &proxies.uvicorn);
    if client.is_some_and(|client| any_contains(&proxies.rollcall, client))
        && let Some(schemes) = sent.first().filter(|schemes| !schemes.is_empty())
    {
        let last = schemes.rsplit(',').next().unwrap_or_default();
        is_https = last.trim().eq_ignore_ascii_case("https");
    }
    is_https
}

/// Whether a Host header, which may have a port, names the computer the browser is on.
fn is_this_computer(host: &str) -> bool {
    let (name, port) = match host.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((name, port)) => (name, port.strip_prefix(':').unwrap_or(port)),
        None => host.split_once(':').unwrap_or((host, "")),
    };
    port.bytes().all(|digit| digit.is_ascii_digit())
        && (name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1")
}

/// The client by uvicorn's rule. An address may have a port. None: what the proxy said isn't an
/// address, so the client is unknown.
fn uvicorns_client(peer: IpAddr, headers: &HeaderMap, proxies: &[Network]) -> Option<IpAddr> {
    if !any_contains(proxies, peer) {
        return Some(peer);
    }
    let forwarded: Vec<String> = headers.get_all(FORWARDED_FOR).iter().map(latin1).collect();
    let forwarded = forwarded.join(",");
    let addresses: Vec<&str> = forwarded
        .split(',')
        .map(|address| without_port(address.trim()))
        .collect();
    match first_outside(&addresses, proxies) {
        // No header, or an empty one.
        "" => Some(peer),
        address => parse_address(address),
    }
}

/// The client by RollCall's rule, which reads only the first of several headers.
fn rollcalls_client(peer: IpAddr, headers: &HeaderMap, proxies: &[Network]) -> Option<IpAddr> {
    if !any_contains(proxies, peer) {
        return Some(peer);
    }
    let forwarded = headers.get(FORWARDED_FOR).map(latin1).unwrap_or_default();
    if forwarded.is_empty() {
        return Some(peer);
    }
    let addresses: Vec<&str> = forwarded.split(',').map(str::trim).collect();
    parse_address(first_outside(&addresses, proxies))
}

/// The last address that isn't a proxy's. If all are, the first.
fn first_outside<'a>(addresses: &[&'a str], proxies: &[Network]) -> &'a str {
    let is_proxy =
        |text: &str| parse_address(text).is_some_and(|address| any_contains(proxies, address));
    addresses
        .iter()
        .rfind(|address| !is_proxy(address))
        .unwrap_or(&addresses[0])
}

/// The address in `10.0.0.1:4711` or `[fd00::1]:4711`. Anything else is left as it is.
fn without_port(text: &str) -> &str {
    if let Some((address, port)) = text.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        let has_port = port.is_empty() || port.starts_with(':');
        return if has_port { address } else { text };
    }
    match text.split_once(':') {
        Some((address, port)) if port.parse::<u16>().is_ok() => address,
        _ => text,
    }
}

fn parse_address(text: &str) -> Option<IpAddr> {
    // An IPv6 address can name a network interface, as in `fe80::1%eth0`.
    if let Some((address, interface)) = text.split_once('%') {
        let address: Ipv6Addr = address.parse().ok()?;
        let named = !interface.is_empty() && !interface.contains('%');
        return named.then_some(IpAddr::V6(address));
    }
    text.parse().ok()
}
