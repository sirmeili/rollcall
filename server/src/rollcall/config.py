"""Server settings, read from environment variables or a `.env` file.

Every setting is listed in docs/configuration.md, except the two for tests only; a change to a
setting here updates that table in the same branch (tests/test_configuration_doc.py checks they
agree).

The Rust front door reads some of them itself (server-rs/src/settings.rs): change those in both.
WEB_DIR is only read there.
"""

import re
from ipaddress import IPv4Network, IPv6Network, ip_network
from pathlib import Path
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field, SecretStr, ValidationInfo, field_validator
from pydantic_settings import BaseSettings, NoDecode, SettingsConfigDict

from rollcall.mail.transport import Security

Network = IPv4Network | IPv6Network
Networks = Annotated[tuple[Network, ...], NoDecode]

PRIVATE_NETWORKS = "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,127.0.0.0/8,::1/128,fc00::/7,fe80::/10"


class PrinterConfig(BaseModel):
    """One entry of PRINTERS: a printer, or an MQTT proxy in front of it."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    name: str = Field(min_length=1, max_length=100)
    host: str = Field(min_length=1, max_length=255)
    port: int = Field(default=8883, ge=1, le=65535)
    # The printer's serial, or the alias a proxy uses in its topics.
    serial: str = Field(pattern=r"^[A-Za-z0-9_-]{1,32}$")
    access_code: SecretStr = Field(min_length=1, max_length=64)


class Settings(BaseSettings):
    # Errors never echo the input, which may be a secret (the salt, an access code).
    model_config = SettingsConfigDict(env_file=".env", extra="ignore", hide_input_in_errors=True)

    database_url: str = "sqlite:///./data/rollcall.db"
    # Encrypts the secrets saved in the app: 32 random bytes in base64. Unset: a key file
    # (settings.key) is created beside the database. Never logged.
    settings_key: SecretStr | None = None
    admin_token: SecretStr | None = None
    # LAN ranges allowed to use bearer tokens, scanner routes and the API docs.
    trusted_networks: Networks = Field(default=PRIVATE_NETWORKS, validate_default=True)
    # Reverse proxies whose X-Forwarded-For header is believed. Empty: none.
    forwarded_allow_ips: Networks = Field(default="", validate_default=True)
    session_days: int = Field(default=30, ge=1, le=365)
    # The time zone for every time the web app shows and for the nightly backup.
    tz: str = "UTC"
    # How often the catalog syncs from the Open Filament Database: off, daily or weekly
    # (at 04:00 in TZ; Mondays for weekly).
    catalog_sync: Literal["off", "daily", "weekly"] = "daily"
    # The largest ΔE (CIEDE2000) at which an in-stock product counts as similar to a
    # catalog color.
    similarity_cutoff: float = Field(default=10.0, ge=0.5, le=50)
    # The Bambu Lab store that Find in store searches: https, with no path.
    store_address: str = "https://us.store.bambulab.com"
    # The currency every price shows in: an ISO 4217 code, display only, never converted.
    currency: str = "USD"
    # Only for local development over plain HTTP; production sits behind HTTPS.
    cookie_secure: bool = True
    # Where the nightly backups go (03:00 in TZ, 14 kept). Unset: no backups.
    backup_dir: Path | None = None
    # Printers to watch over MQTT, as a JSON list (see PrinterConfig).
    printers: list[PrinterConfig] = Field(default_factory=list)
    # The tag key-derivation constant (hex), served to devices at /devices/provisioning.
    # Never in the repo, never logged.
    bambu_kdf_salt: SecretStr | None = None
    # A Cloudflare Access service token, handed to paired phones with the salt so the app
    # can pass Access in front of the web app when away from home. The secret is never
    # logged.
    cf_access_client_id: str | None = None
    cf_access_client_secret: SecretStr | None = None
    # Home Assistant's MQTT broker, for discovery entities: mqtt://host[:port] or
    # mqtts://host[:port]. Unset: no entities are published.
    mqtt_url: str | None = None
    mqtt_user: str | None = None
    mqtt_password: SecretStr | None = None
    # Home Assistant's MQTT discovery prefix (its default is "homeassistant").
    ha_discovery_prefix: str = Field(
        default="homeassistant", pattern=r"^[A-Za-z0-9_-]{1,64}(/[A-Za-z0-9_-]{1,64}){0,3}$"
    )

    # The mail server for emails to users. Unset host: email is off. The password is never
    # logged or returned.
    smtp_host: str | None = None
    smtp_port: int = Field(default=587, ge=1, le=65535)
    smtp_security: Security = "starttls"
    smtp_user: str | None = None
    smtp_password: SecretStr | None = None
    smtp_from: str | None = None
    # The address the family opens RollCall at, for links in emails: https, with no path.
    # Unset: emails have no links.
    public_url: str | None = None

    # Firebase, for phone notifications through Google's push service (FCM) to the google
    # app flavor: the client settings handed to phones, and the service-account key the
    # server sends with. Unset: phones use a UnifiedPush distributor. The key is never logged
    # or returned.
    firebase_project_id: str | None = None
    firebase_app_id: str | None = None
    firebase_api_key: str | None = None
    firebase_sender_id: str | None = None
    firebase_service_account: SecretStr | None = None

    # Home Assistant itself, for firing events through its REST API, with a long-lived
    # access token. Unset: no events are fired. The token is never logged.
    ha_url: str | None = None
    ha_token: SecretStr | None = None

    # For tests only, and so left out of docs/configuration.md: where a fake that runs outside
    # the server stands in for FCM (up to the path) and for Google's OAuth token endpoint (the
    # whole URL). Unset: Google's own.
    test_fcm_url: str | None = None
    test_oauth_url: str | None = None
    # The same for the catalog's two files, as whole URLs.
    test_ofdb_url: str | None = None
    test_bambustudio_url: str | None = None

    @field_validator("ha_url")
    @classmethod
    def _ha_url(cls, value: str | None) -> str | None:
        if value is None or not value.strip():
            return None
        from rollcall.ha.rest import parse_ha_url

        return parse_ha_url(value.strip())

    @field_validator("store_address")
    @classmethod
    def _store_address(cls, value: str) -> str:
        from rollcall.app_settings.registry import store_address

        return store_address(value.strip())

    @field_validator("currency")
    @classmethod
    def _currency(cls, value: str) -> str:
        from rollcall.app_settings.registry import currency

        return currency(value.strip())

    @field_validator("public_url")
    @classmethod
    def _public_url(cls, value: str | None) -> str | None:
        if value is None or not value.strip():
            return None
        from rollcall.app_settings.registry import public_url

        return public_url(value.strip())

    @field_validator("smtp_host", "smtp_user", "smtp_from")
    @classmethod
    def _smtp_text(cls, value: str | None, info: ValidationInfo) -> str | None:
        value = value.strip() if value is not None else ""
        if not value:
            return None
        from rollcall.app_settings.registry import smtp_from, smtp_host

        checks = {"smtp_host": smtp_host, "smtp_from": smtp_from}
        check = checks.get(info.field_name or "")
        return check(value) if check else value

    @field_validator("smtp_password")
    @classmethod
    def _blank_password(cls, value: SecretStr | None) -> SecretStr | None:
        if value is None or not value.get_secret_value():
            return None
        return value

    @field_validator("ha_token")
    @classmethod
    def _blank_token(cls, value: SecretStr | None) -> SecretStr | None:
        if value is None or not value.get_secret_value().strip():
            return None
        return SecretStr(value.get_secret_value().strip())

    @field_validator("mqtt_url")
    @classmethod
    def _mqtt_url(cls, value: str | None) -> str | None:
        if value is None or not value.strip():
            return None
        # Parsing checks the value; the messages do not repeat it.
        from rollcall.ha.broker import parse_mqtt_url

        parse_mqtt_url(value.strip())
        return value.strip()

    @field_validator("mqtt_user")
    @classmethod
    def _blank_is_none(cls, value: str | None) -> str | None:
        return value.strip() or None if value is not None else None

    @field_validator("bambu_kdf_salt")
    @classmethod
    def _hex_salt(cls, value: SecretStr | None) -> SecretStr | None:
        if value is None:
            return None
        text = value.get_secret_value().strip()
        if not text:
            return None
        # The message must not echo the value.
        if not re.fullmatch(r"(?:[0-9A-Fa-f]{2}){1,64}", text):
            raise ValueError("BAMBU_KDF_SALT must be hex (an even number of digits, at most 128)")
        return SecretStr(text.upper())

    @field_validator("tz")
    @classmethod
    def _time_zone(cls, value: str) -> str:
        from rollcall.app_settings.registry import time_zones

        value = value.strip() or "UTC"
        if value not in time_zones():
            raise ValueError("TZ must be a time zone name such as America/New_York or UTC")
        return value

    @field_validator("printers")
    @classmethod
    def _unique_serials(cls, value: list[PrinterConfig]) -> list[PrinterConfig]:
        serials = [p.serial for p in value]
        if len(set(serials)) != len(serials):
            raise ValueError("each printer needs its own serial")
        return value

    @field_validator("trusted_networks", "forwarded_allow_ips", mode="before")
    @classmethod
    def _parse_networks(cls, value: Any) -> Any:
        if isinstance(value, str):
            return tuple(
                ip_network(part.strip(), strict=False) for part in value.split(",") if part.strip()
            )
        return value
