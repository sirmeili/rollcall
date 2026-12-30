//! Networks in a setting, such as `192.168.0.0/16`, and whether an address is in one.

use std::net::{IpAddr, Ipv4Addr};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Network {
    /// The network's first address.
    first: IpAddr,
    /// How many of an address's first bits all addresses in the network share.
    shared_bits: u32,
}

impl Network {
    /// Read `address/bits`, `address/netmask` or one address alone. The address may be any in the
    /// network. None if it is none of these.
    pub fn parse(text: &str) -> Option<Self> {
        let (address, size) = split(text)?;
        let first = first_address(address, size);
        Some(Self {
            first,
            shared_bits: size,
        })
    }

    /// The same, but the address must be the network's first.
    pub fn parse_exact(text: &str) -> Option<Self> {
        let (address, _) = split(text)?;
        Self::parse(text).filter(|network| network.first == address)
    }

    /// IPv4 and IPv6 addresses are never in each other's networks.
    pub fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.first.is_ipv4()
            && first_address(address, self.shared_bits) == self.first
    }
}

/// Whether an address is in any of the networks.
pub fn any_contains(networks: &[Network], address: IpAddr) -> bool {
    networks.iter().any(|network| network.contains(address))
}

fn split(text: &str) -> Option<(IpAddr, u32)> {
    let (address, size) = match text.split_once('/') {
        Some((address, size)) => (address, Some(size)),
        None => (text, None),
    };
    let address: IpAddr = address.parse().ok()?;
    let longest = if address.is_ipv4() { 32 } else { 128 };
    let bits = match size {
        None => longest,
        Some(size) if !size.is_empty() && size.bytes().all(|digit| digit.is_ascii_digit()) => {
            size.parse().ok()?
        }
        Some(mask) if address.is_ipv4() => netmask_bits(mask.parse().ok()?)?,
        Some(_) => return None,
    };
    (bits <= longest).then_some((address, bits))
}

/// How many bits `255.255.0.0` stands for, or its reverse, `0.0.255.255`.
fn netmask_bits(mask: Ipv4Addr) -> Option<u32> {
    let mask = u32::from(mask);
    if mask.count_ones() == mask.leading_ones() {
        return Some(mask.count_ones());
    }
    (mask.count_ones() == mask.trailing_ones()).then_some(mask.leading_zeros())
}

/// The address with every bit after the shared ones set to 0.
fn first_address(address: IpAddr, shared_bits: u32) -> IpAddr {
    match address {
        // Shifting by every bit there is gives None: no bit is shared.
        IpAddr::V4(address) => {
            let mask = u32::MAX.checked_shl(32 - shared_bits).unwrap_or(0);
            IpAddr::V4((u32::from(address) & mask).into())
        }
        IpAddr::V6(address) => {
            let mask = u128::MAX.checked_shl(128 - shared_bits).unwrap_or(0);
            IpAddr::V6((u128::from(address) & mask).into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains(network: &str, address: &str) -> bool {
        Network::parse(network)
            .unwrap()
            .contains(address.parse().unwrap())
    }

    #[test]
    fn a_network_holds_the_addresses_that_start_like_it() {
        for (network, inside, outside) in [
            ("192.168.0.0/16", "192.168.255.1", "192.169.0.1"),
            ("192.168.1.77/24", "192.168.1.1", "192.168.2.1"),
            ("172.16.0.0/12", "172.31.0.1", "172.32.0.1"),
            ("192.168.1.5", "192.168.1.5", "192.168.1.4"),
            ("10.0.0.0/255.0.0.0", "10.9.9.9", "11.0.0.1"),
            ("10.0.0.0/0.255.255.255", "10.9.9.9", "11.0.0.1"),
            ("fc00::/7", "fd00::5", "fe80::1"),
            ("::1", "::1", "::2"),
            // Every IPv4 address, but no IPv6 one, not even one that holds an IPv4 address.
            ("0.0.0.0/0", "203.0.113.7", "::ffff:203.0.113.7"),
            ("::/0", "2001:db8::1", "10.0.0.1"),
        ] {
            assert!(contains(network, inside), "{inside} in {network}");
            assert!(!contains(network, outside), "{outside} in {network}");
        }
    }

    #[test]
    fn anything_else_is_not_a_network() {
        for text in [
            "",
            "home",
            "10.0.0/8",
            "010.0.0.0/8",
            "10.0.0.0/33",
            "10.0.0.0/",
            "10.0.0.0/+8",
            "10.0.0.0/-1",
            "10.0.0.0/255.0.255.0",
            "::1/129",
            "::1/255.0.0.0",
            "10.0.0.0/8/8",
        ] {
            assert_eq!(Network::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn an_exact_network_starts_at_its_address() {
        assert!(Network::parse_exact("192.168.1.0/24").is_some());
        assert!(Network::parse_exact("192.168.1.5").is_some());
        assert_eq!(Network::parse_exact("192.168.1.5/24"), None);
    }
}
