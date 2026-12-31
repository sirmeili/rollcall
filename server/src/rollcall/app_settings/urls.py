"""The checks of the Home Assistant addresses, MQTT_URL and HA_URL, for `.env` and the settings
registry. The Rust server uses the addresses (`server-rs/src/home_assistant/`); this process only
checks them, so a bad `.env` value still stops the server as it did."""

from urllib.parse import urlsplit

DEFAULT_PORTS = {"mqtt": 1883, "mqtts": 8883}


def parse_mqtt_url(url: str) -> tuple[str, int, bool]:
    """Host, port and whether to use TLS. Errors never repeat the URL, which could hold a
    password someone pasted into it."""
    try:
        parts = urlsplit(url)
        port = parts.port
    except ValueError:
        raise ValueError("MQTT_URL must look like mqtt://host:1883 or mqtts://host:8883") from None
    if parts.scheme not in DEFAULT_PORTS:
        raise ValueError("MQTT_URL must start with mqtt:// or mqtts://")
    if parts.username is not None or parts.password is not None:
        raise ValueError("put the MQTT user and password in MQTT_USER and MQTT_PASSWORD")
    if not parts.hostname:
        raise ValueError("MQTT_URL needs a host, such as mqtt://homeassistant.local:1883")
    if parts.path not in ("", "/") or parts.query or parts.fragment:
        raise ValueError("MQTT_URL must not have a path, ? or #")
    return parts.hostname, port or DEFAULT_PORTS[parts.scheme], parts.scheme == "mqtts"


def parse_ha_url(url: str) -> str:
    """The address without a trailing slash. Errors never repeat it."""
    try:
        parts = urlsplit(url)
        parts.port  # noqa: B018 - raises for a bad port
    except ValueError:
        raise ValueError("HA_URL must look like http://homeassistant.local:8123") from None
    if parts.scheme not in ("http", "https"):
        raise ValueError("HA_URL must start with http:// or https://")
    if parts.username is not None or parts.password is not None:
        raise ValueError("HA_URL must not include a user name; use HA_TOKEN")
    if not parts.hostname:
        raise ValueError("HA_URL needs a host, such as http://homeassistant.local:8123")
    if parts.query or parts.fragment:
        raise ValueError("HA_URL must not have ? or #")
    return url.rstrip("/")
