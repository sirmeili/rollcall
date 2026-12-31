"""The checks of MQTT_URL and HA_URL, which this process still makes of `.env` and the
settings registry. Moved from tests/ha/test_broker.py and tests/ha/test_ha_rest.py."""

import pytest
from pydantic import SecretStr, ValidationError

from rollcall.app_settings.urls import parse_ha_url, parse_mqtt_url
from rollcall.config import Settings

TOKEN = SecretStr("ha-long-lived-token")


@pytest.mark.parametrize(
    ("url", "expected"),
    [
        ("mqtt://homeassistant.local", ("homeassistant.local", 1883, False)),
        ("mqtt://10.0.0.5:1884/", ("10.0.0.5", 1884, False)),
        ("mqtts://broker.example.com", ("broker.example.com", 8883, True)),
        ("mqtts://[fd00::5]:9000", ("fd00::5", 9000, True)),
    ],
)
def test_reads_host_port_and_tls(url: str, expected: tuple[str, int, bool]) -> None:
    assert parse_mqtt_url(url) == expected


@pytest.mark.parametrize(
    ("url", "message"),
    [
        ("http://host", "mqtt:// or mqtts://"),
        ("host:1883", "mqtt:// or mqtts://"),
        ("mqtt://user:hunter2@host", "MQTT_USER and MQTT_PASSWORD"),
        ("mqtt://:1883", "needs a host"),
        ("mqtt://host/topic", "path"),
        ("mqtt://host?x=1", "path"),
        ("mqtt://host:99999", "must look like"),
    ],
)
def test_refuses_bad_urls_without_repeating_them(url: str, message: str) -> None:
    with pytest.raises(ValueError, match=message) as error:
        parse_mqtt_url(url)
    assert "hunter2" not in str(error.value)


def test_settings_read_the_broker(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("MQTT_URL", " mqtt://homeassistant.local:1883 ")
    monkeypatch.setenv("MQTT_USER", " filament ")
    monkeypatch.setenv("MQTT_PASSWORD", "broker-secret")

    settings = Settings(_env_file=None)  # type: ignore[call-arg]

    assert settings.mqtt_url == "mqtt://homeassistant.local:1883"
    assert settings.mqtt_user == "filament"
    assert settings.mqtt_password is not None
    assert "broker-secret" not in repr(settings)
    assert settings.ha_discovery_prefix == "homeassistant"


def test_settings_default_to_no_broker(monkeypatch: pytest.MonkeyPatch) -> None:
    for name in ("MQTT_URL", "MQTT_USER", "MQTT_PASSWORD", "HA_DISCOVERY_PREFIX"):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv("MQTT_USER", "  ")

    settings = Settings(_env_file=None)  # type: ignore[call-arg]

    assert settings.mqtt_url is None and settings.mqtt_user is None


def test_a_blank_url_is_unset(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("MQTT_URL", " ")
    assert Settings(_env_file=None).mqtt_url is None  # type: ignore[call-arg]


@pytest.mark.parametrize(
    ("name", "value"),
    [
        ("MQTT_URL", "mqtt://user:hunter2@host"),
        ("HA_DISCOVERY_PREFIX", "home assistant"),
        ("HA_DISCOVERY_PREFIX", "/homeassistant"),
    ],
)
def test_bad_settings_are_refused_without_echoing(
    monkeypatch: pytest.MonkeyPatch, name: str, value: str
) -> None:
    monkeypatch.setenv(name, value)

    with pytest.raises(ValidationError) as error:
        Settings(_env_file=None)  # type: ignore[call-arg]

    assert value not in str(error.value)
    assert "hunter2" not in str(error.value)


@pytest.mark.parametrize(
    ("url", "message"),
    [
        ("ftp://ha", "http:// or https://"),
        ("homeassistant.local:8123", "http:// or https://"),
        ("http://me:secret@ha", "HA_TOKEN"),
        ("http://", "needs a host"),
        ("http://ha?x=1", r"\? or #"),
        ("http://ha:99999", "must look like"),
    ],
)
def test_bad_addresses_are_refused_without_repeating_them(url: str, message: str) -> None:
    with pytest.raises(ValueError, match=message) as error:
        parse_ha_url(url)
    assert "secret" not in str(error.value)


def test_addresses_lose_their_trailing_slash() -> None:
    assert parse_ha_url("http://homeassistant.local:8123/") == "http://homeassistant.local:8123"


def test_settings_read_home_assistant(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("HA_URL", " http://homeassistant.local:8123/ ")
    monkeypatch.setenv("HA_TOKEN", f" {TOKEN.get_secret_value()} ")

    settings = Settings(_env_file=None)  # type: ignore[call-arg]

    assert settings.ha_url == "http://homeassistant.local:8123"
    assert settings.ha_token == TOKEN
    assert TOKEN.get_secret_value() not in repr(settings)


def test_blank_settings_are_unset(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("HA_URL", " ")
    monkeypatch.setenv("HA_TOKEN", " ")
    settings = Settings(_env_file=None)  # type: ignore[call-arg]
    assert settings.ha_url is None and settings.ha_token is None


def test_a_bad_address_setting_is_refused_without_echoing(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("HA_URL", "http://me:hunter2@ha")
    with pytest.raises(ValidationError) as error:
        Settings(_env_file=None)  # type: ignore[call-arg]
    assert "hunter2" not in str(error.value)
