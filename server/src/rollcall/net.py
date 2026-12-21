"""Client addresses behind a reverse proxy, and the LAN check.

`X-Forwarded-For` is believed only when the direct peer is a configured proxy
(`FORWARDED_ALLOW_IPS`). The header is read from the right, skipping proxy addresses,
so a client cannot pretend to be on the LAN by sending its own header. `X-Forwarded-Proto`
is believed on the same terms.
"""

from collections.abc import Iterable
from ipaddress import IPv4Address, IPv6Address, ip_address

from starlette.requests import HTTPConnection

from rollcall.config import Network, Settings

Address = IPv4Address | IPv6Address

LOOPBACK_HOSTS = frozenset({"localhost", "127.0.0.1", "::1"})


def parse_ip(value: str | None) -> Address | None:
    if not value:
        return None
    try:
        return ip_address(value.strip())
    except ValueError:
        return None


def _within(address: Address, networks: Iterable[Network]) -> bool:
    return any(address.version == net.version and address in net for net in networks)


def _peer(request: HTTPConnection) -> Address | None:
    return parse_ip(request.client.host if request.client else None)


def _from_proxy(request: HTTPConnection, settings: Settings) -> bool:
    """True if the direct peer is a configured proxy, whose forwarded headers are believed."""
    peer = _peer(request)
    return peer is not None and _within(peer, settings.forwarded_allow_ips)


def client_ip(request: HTTPConnection, settings: Settings) -> Address | None:
    """The real client address, or None if it cannot be determined."""
    peer = _peer(request)
    if peer is None or not _within(peer, settings.forwarded_allow_ips):
        return peer
    forwarded = request.headers.get("x-forwarded-for")
    if not forwarded:
        return peer
    hops = [part.strip() for part in forwarded.split(",")]
    for hop in reversed(hops):
        address = parse_ip(hop)
        if address is None:
            return None
        if not _within(address, settings.forwarded_allow_ips):
            return address
    return parse_ip(hops[0])


def keeps_secure_cookies(request: HTTPConnection, settings: Settings) -> bool:
    """True if the client reached the app over HTTPS, or at a loopback host, where browsers
    keep Secure cookies. A configured proxy's `X-Forwarded-Proto` gives the client's scheme;
    as with `X-Forwarded-For`, only its rightmost entry, which that proxy set, is believed."""
    if request.url.hostname in LOOPBACK_HOSTS:
        return True
    scheme = request.url.scheme
    forwarded = request.headers.get("x-forwarded-proto")
    if forwarded and _from_proxy(request, settings):
        scheme = forwarded.split(",")[-1].strip().lower()
    return scheme == "https"


def is_trusted(request: HTTPConnection, settings: Settings) -> bool:
    """True if the client is on a trusted network (the LAN)."""
    address = client_ip(request, settings)
    return address is not None and _within(address, settings.trusted_networks)
