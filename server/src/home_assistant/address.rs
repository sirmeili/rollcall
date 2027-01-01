//! Where Home Assistant is: MQTT_URL for its broker, and HA_URL for its REST API. Each is read as
//! Python's `urllib.parse.urlsplit` reads it, so the same values are taken and refused. The
//! messages never repeat the value, which could hold a password someone pasted into it.

use std::net::{Ipv4Addr, Ipv6Addr};

use unicode_normalization::UnicodeNormalization;

/// A broker's address.
#[derive(Clone, Debug, PartialEq)]
pub struct BrokerAddress {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

pub fn broker_address(url: &str) -> Result<BrokerAddress, &'static str> {
    let wrong = "MQTT_URL must look like mqtt://host:1883 or mqtts://host:8883";
    let parts = Parts::split(url).ok_or(wrong)?;
    let port = parts.port().ok_or(wrong)?;
    let default = match parts.scheme.as_str() {
        "mqtt" => 1883,
        "mqtts" => 8883,
        _ => return Err("MQTT_URL must start with mqtt:// or mqtts://"),
    };
    if parts.has_login() {
        return Err("put the MQTT user and password in MQTT_USER and MQTT_PASSWORD");
    }
    let host = parts.hostname();
    if host.is_empty() {
        return Err("MQTT_URL needs a host, such as mqtt://homeassistant.local:1883");
    }
    if !["", "/"].contains(&parts.path.as_str()) || parts.has_query_or_fragment() {
        return Err("MQTT_URL must not have a path, ? or #");
    }
    Ok(BrokerAddress {
        host,
        // Port 0 is no port, as in Python.
        port: port.filter(|port| *port != 0).unwrap_or(default),
        tls: parts.scheme == "mqtts",
    })
}

/// The address without the slashes at its end.
pub fn api_address(url: &str) -> Result<String, &'static str> {
    let wrong = "HA_URL must look like http://homeassistant.local:8123";
    let parts = Parts::split(url).ok_or(wrong)?;
    parts.port().ok_or(wrong)?;
    if !["http", "https"].contains(&parts.scheme.as_str()) {
        return Err("HA_URL must start with http:// or https://");
    }
    if parts.has_login() {
        return Err("HA_URL must not include a user name; use HA_TOKEN");
    }
    if parts.hostname().is_empty() {
        return Err("HA_URL needs a host, such as http://homeassistant.local:8123");
    }
    if parts.has_query_or_fragment() {
        return Err("HA_URL must not have ? or #");
    }
    Ok(url.trim_end_matches('/').to_owned())
}

/// A URL in its parts, as `urlsplit` gives them.
struct Parts {
    scheme: String,
    netloc: String,
    path: String,
    query: String,
    fragment: String,
}

impl Parts {
    /// None where `urlsplit` raises ValueError.
    fn split(url: &str) -> Option<Self> {
        let url: String = url.chars().filter(|c| !"\t\r\n".contains(*c)).collect();
        let mut rest = url.trim_start_matches(|c: char| c <= ' ');
        let mut scheme = String::new();
        if let Some(colon) = rest.find(':') {
            let name = &rest[..colon];
            let is_scheme = name.starts_with(|c: char| c.is_ascii_alphabetic())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
            if is_scheme {
                scheme = name.to_ascii_lowercase();
                rest = &rest[colon + 1..];
            }
        }
        let mut netloc = "";
        if let Some(after) = rest.strip_prefix("//") {
            let end = after.find(['/', '?', '#']).unwrap_or(after.len());
            (netloc, rest) = after.split_at(end);
            if netloc.contains('[') != netloc.contains(']') {
                return None;
            }
            if netloc.contains('[') && !is_bracketed_netloc(netloc) {
                return None;
            }
        }
        let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        if !is_netloc_unchanged_by_nfkc(netloc) {
            return None;
        }
        Some(Self {
            scheme,
            netloc: netloc.to_owned(),
            path: path.to_owned(),
            query: query.to_owned(),
            fragment: fragment.to_owned(),
        })
    }

    fn has_login(&self) -> bool {
        self.netloc.contains('@')
    }

    fn has_query_or_fragment(&self) -> bool {
        !self.query.is_empty() || !self.fragment.is_empty()
    }

    /// The host and the port's text, as `_hostinfo` gives them.
    fn host_info(&self) -> (&str, &str) {
        let info = self
            .netloc
            .rsplit_once('@')
            .map_or(&*self.netloc, |(_, info)| info);
        match info.split_once('[') {
            Some((_, bracketed)) => {
                let (host, after) = bracketed.split_once(']').unwrap_or((bracketed, ""));
                (host, after.split_once(':').map_or("", |(_, port)| port))
            }
            None => info.split_once(':').unwrap_or((info, "")),
        }
    }

    /// Lowercase, but not its zone. Empty for none.
    fn hostname(&self) -> String {
        let (host, _) = self.host_info();
        match host.split_once('%') {
            Some((address, zone)) => format!("{}%{zone}", address.to_lowercase()),
            None => host.to_lowercase(),
        }
    }

    /// Some(None) for no port, and None for one that isn't a port.
    fn port(&self) -> Option<Option<u16>> {
        let (_, port) = self.host_info();
        if port.is_empty() {
            return Some(None);
        }
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let digits = port.trim_start_matches('0');
        if digits.len() > 5 {
            return None;
        }
        // All zeros is 0.
        let number: u32 = digits.parse().unwrap_or(0);
        u16::try_from(number).ok().map(Some)
    }
}

/// Python's `_check_bracketed_netloc`: after the last `@`, nothing before the `[`, nothing
/// after the `]` but a `:port`, and a host that may be in brackets. With no `[` there, the host
/// before any `:` is checked as one.
fn is_bracketed_netloc(netloc: &str) -> bool {
    let info = netloc.rsplit_once('@').map_or(netloc, |(_, info)| info);
    let host = match info.split_once('[') {
        Some((before, _)) if !before.is_empty() => return false,
        Some((_, bracketed)) => {
            let (host, after) = bracketed.split_once(']').unwrap_or((bracketed, ""));
            if !after.is_empty() && !after.starts_with(':') {
                return false;
            }
            host
        }
        None => info.split_once(':').map_or(info, |(host, _)| host),
    };
    is_bracketed_host(host)
}

/// What may be in brackets: an IPv6 address, maybe with a zone, or an IPvFuture one.
fn is_bracketed_host(host: &str) -> bool {
    if let Some(future) = host.strip_prefix('v') {
        let (version, address) = future.split_once('.').unwrap_or((future, ""));
        return !version.is_empty()
            && version.bytes().all(|byte| byte.is_ascii_hexdigit())
            && !address.is_empty();
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return false;
    }
    let address = match host.split_once('%') {
        Some((address, zone)) if !zone.is_empty() && !zone.contains('%') => address,
        Some(_) => return false,
        None => host,
    };
    address.parse::<Ipv6Addr>().is_ok()
}

/// Python refuses a host that NFKC turns into one with `/?#@:` that weren't there.
fn is_netloc_unchanged_by_nfkc(netloc: &str) -> bool {
    if netloc.is_ascii() {
        return true;
    }
    let without: String = netloc.chars().filter(|c| !"@:#?".contains(*c)).collect();
    let normalized: String = without.nfkc().collect();
    normalized == without || !normalized.contains(['/', '?', '#', '@', ':'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn broker(host: &str, port: u16, tls: bool) -> Result<BrokerAddress, &'static str> {
        Ok(BrokerAddress {
            host: host.to_owned(),
            port,
            tls,
        })
    }

    /// What Python 3.12's `parse_mqtt_url` gave for each.
    #[test]
    fn a_broker_s_address_is_read_as_python_reads_it() {
        let wrong = "MQTT_URL must look like mqtt://host:1883 or mqtts://host:8883";
        for (url, expected) in [
            ("mqtt://ha.local", broker("ha.local", 1883, false)),
            ("mqtts://ha.local", broker("ha.local", 8883, true)),
            ("MQTT://HA.Local:1884/", broker("ha.local", 1884, false)),
            ("mqtt://ha.local:0", broker("ha.local", 1883, false)),
            ("mqtt://ha.local:", broker("ha.local", 1883, false)),
            ("mqtt://ha.local:00080", broker("ha.local", 80, false)),
            ("mqtt://[::1]:1884", broker("::1", 1884, false)),
            ("mqtt://[FE80::1%Eth0]", broker("fe80::1%Eth0", 1883, false)),
            ("\tmqtt://ha.lo\ncal", broker("ha.local", 1883, false)),
            ("mqtt://ha.local:65536", Err(wrong)),
            ("mqtt://ha.local:-1", Err(wrong)),
            ("mqtt://ha.local:1_000", Err(wrong)),
            ("mqtt://[1.2.3.4]", Err(wrong)),
            ("mqtt://[::1%]", Err(wrong)),
            ("mqtt://[::1", Err(wrong)),
            ("mqtt://::1]", Err(wrong)),
            ("mqtt://[vx.1]", Err(wrong)),
            ("mqtt://a[::1]:1883", Err(wrong)),
            ("mqtt://[::1]x", Err(wrong)),
            ("mqtt://[::1]:1883x", Err(wrong)),
            ("mqtt://[::1]]", Err(wrong)),
            ("mqtt://[::1][::2]", Err(wrong)),
            ("mqtt://[::1]@host", Err(wrong)),
            ("mqtt://[::1]@a]", Err(wrong)),
            ("mqtt://u@a[::1]", Err(wrong)),
            ("mqtt://a@[::1]x", Err(wrong)),
            (
                "mqtt://u@[::1]:1883",
                Err("put the MQTT user and password in MQTT_USER and MQTT_PASSWORD"),
            ),
            (
                "mqtt://[x]@[::2]",
                Err("put the MQTT user and password in MQTT_USER and MQTT_PASSWORD"),
            ),
            ("http://ha.local:99999", Err(wrong)),
            ("mqtt://ha\u{FF03}local", Err(wrong)),
            ("mqtt://[v1.a]", broker("v1.a", 1883, false)),
            (
                "mqtt://ha.lo\u{FF43}al",
                broker("ha.lo\u{FF43}al", 1883, false),
            ),
            (
                "ws://ha.local",
                Err("MQTT_URL must start with mqtt:// or mqtts://"),
            ),
            (
                "ha.local:1883",
                Err("MQTT_URL must start with mqtt:// or mqtts://"),
            ),
            (
                "mqtt://user@ha.local",
                Err("put the MQTT user and password in MQTT_USER and MQTT_PASSWORD"),
            ),
            (
                "mqtt://:1883",
                Err("MQTT_URL needs a host, such as mqtt://homeassistant.local:1883"),
            ),
            (
                "mqtt:ha.local",
                Err("MQTT_URL needs a host, such as mqtt://homeassistant.local:1883"),
            ),
            (
                "mqtt://ha.local//",
                Err("MQTT_URL must not have a path, ? or #"),
            ),
            ("mqtt://ha.local?", broker("ha.local", 1883, false)),
            (
                "mqtt://ha.local#a",
                Err("MQTT_URL must not have a path, ? or #"),
            ),
        ] {
            assert_eq!(broker_address(url), expected, "{url:?}");
        }
    }

    /// What Python 3.12's `parse_ha_url` gave for each.
    #[test]
    fn home_assistant_s_address_is_read_as_python_reads_it() {
        let wrong = "HA_URL must look like http://homeassistant.local:8123";
        for (url, expected) in [
            ("http://ha.local:8123", Ok("http://ha.local:8123")),
            ("https://ha.local/path//", Ok("https://ha.local/path")),
            ("HTTP://ha.local", Ok("HTTP://ha.local")),
            ("http://[::1]:8123/", Ok("http://[::1]:8123")),
            ("http://ha.local:70000", Err(wrong)),
            ("http://ha.local:x", Err(wrong)),
            ("http://ha[::1]:8123", Err(wrong)),
            ("http://[::1]x:8123", Err(wrong)),
            ("http://[::1]@host", Err(wrong)),
            ("ftp://ha.local:x", Err(wrong)),
            (
                "ftp://ha.local",
                Err("HA_URL must start with http:// or https://"),
            ),
            (
                "http://u:p@ha.local",
                Err("HA_URL must not include a user name; use HA_TOKEN"),
            ),
            (
                "http:///api",
                Err("HA_URL needs a host, such as http://homeassistant.local:8123"),
            ),
            ("http://ha.local/?a", Err("HA_URL must not have ? or #")),
        ] {
            let expected = expected.map(str::to_owned);
            assert_eq!(api_address(url), expected, "{url:?}");
        }
    }
}
