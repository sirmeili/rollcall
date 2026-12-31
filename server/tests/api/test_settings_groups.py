"""What a device is given of the General and Scanners settings: saved values take effect at
once."""

import logging

import pytest
from api_helpers import (
    ADMIN_TOKEN,
    BASE_URL,
    INTERNET_CLIENT,
    LAN_CLIENT,
    admin,
    bearer,
    browser,
    register,
    save_settings,
    signed_in,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from pydantic import SecretStr

from rollcall.config import Settings
from rollcall.domain.enums import Role
from rollcall.main import create_app

SALT = "00112233445566778899AABBCCDDEEFF"  # made up; the real constant is never in the repo
# A made-up Cloudflare Access service token, in Cloudflare's format.
ACCESS_ID = "0123456789abcdef0123456789abcdef.access"
ACCESS_SECRET = "f" * 24 + "0123456789abcdef" * 2 + "e" * 8
# The format Cloudflare uses since 2026-08-26: a prefix, 40 characters and a checksum.
NEW_ACCESS_SECRET = "cfast_" + "Ab3" * 13 + "x" + "Zz09Zz09"


def test_a_paired_phone_reads_the_currency_saved_by_an_admin(client: TestClient) -> None:
    # A phone paired with a code acts for no user, so it has no /auth/me to read it from.
    token = register(client)
    save_settings(client, {"bambu_kdf_salt": SALT})
    url = "/api/v1/devices/provisioning"
    assert client.get(url, headers=bearer(token)).json()["currency"] == "USD"

    save_settings(client, {"currency": "EUR"})

    assert client.get(url, headers=bearer(token)).json()["currency"] == "EUR"


def test_a_salt_saved_in_the_app_is_served_to_devices_and_never_shown(
    app: FastAPI, client: TestClient, caplog: pytest.LogCaptureFixture
) -> None:
    caplog.set_level(logging.DEBUG)
    token = register(client)
    url = "/api/v1/devices/provisioning"
    assert client.get(url, headers=bearer(token)).status_code == 503

    save_settings(client, {"bambu_kdf_salt": SALT.lower()})

    assert client.get(url, headers=bearer(token)).json() == {
        "kdf_salt": SALT,
        "access": None,
        "records": True,
        "user_phone": False,
        "currency": "USD",
    }
    assert SALT not in caplog.text.upper()


def test_an_access_token_saved_in_the_app_goes_to_devices_and_never_shows_its_secret(
    app: FastAPI, client: TestClient, caplog: pytest.LogCaptureFixture
) -> None:
    caplog.set_level(logging.DEBUG)
    token = register(client)
    url = "/api/v1/devices/provisioning"

    save_settings(
        client,
        {
            "bambu_kdf_salt": SALT,
            "cf_access_client_id": ACCESS_ID,
            "cf_access_client_secret": ACCESS_SECRET,
        },
    )

    provisioning = client.get(url, headers=bearer(token))
    assert provisioning.json()["access"] == {
        "client_id": ACCESS_ID,
        "client_secret": ACCESS_SECRET,
    }
    assert provisioning.headers["cache-control"] == "no-store"
    assert ACCESS_SECRET not in caplog.text


@pytest.mark.parametrize("secret", [NEW_ACCESS_SECRET, ACCESS_SECRET])
def test_both_cloudflare_secret_formats_are_saved_and_handed_out_whole(
    client: TestClient, secret: str
) -> None:
    token = register(client)

    save_settings(
        client,
        {
            "bambu_kdf_salt": SALT,
            "cf_access_client_id": ACCESS_ID,
            "cf_access_client_secret": secret,
        },
    )

    provisioning = client.get("/api/v1/devices/provisioning", headers=bearer(token))
    assert provisioning.json()["access"]["client_secret"] == secret


def test_half_an_access_token_is_not_handed_out(client: TestClient) -> None:
    token = register(client)
    url = "/api/v1/devices/provisioning"
    save_settings(client, {"bambu_kdf_salt": SALT})
    assert client.get(url, headers=bearer(token)).json()["access"] is None

    save_settings(client, {"cf_access_client_id": ACCESS_ID})
    assert client.get(url, headers=bearer(token)).json()["access"] is None

    save_settings(client, {"cf_access_client_id": "", "cf_access_client_secret": ACCESS_SECRET})
    assert client.get(url, headers=bearer(token)).json()["access"] is None


def test_the_access_token_is_only_for_lan_devices(app: FastAPI, client: TestClient) -> None:
    token = register(client)
    save_settings(
        client,
        {
            "bambu_kdf_salt": SALT,
            "cf_access_client_id": ACCESS_ID,
            "cf_access_client_secret": ACCESS_SECRET,
        },
    )
    url = "/api/v1/devices/provisioning"
    user = signed_in(app, Role.ADMIN)

    assert client.get(url).status_code == 401
    assert client.get(url, headers=admin()).status_code == 403
    assert user.get(url).status_code == 401
    with browser(app, INTERNET_CLIENT) as outside:
        response = outside.get(url, headers=bearer(token))
    assert response.status_code == 403
    assert ACCESS_SECRET not in response.text


def test_an_access_token_can_come_from_env(db_url: str) -> None:
    settings = Settings(
        database_url=db_url,
        admin_token=ADMIN_TOKEN,
        bambu_kdf_salt=SecretStr(SALT),
        cf_access_client_id=ACCESS_ID,
        cf_access_client_secret=SecretStr(ACCESS_SECRET),
        _env_file=None,
    )
    with TestClient(create_app(settings), base_url=BASE_URL, client=LAN_CLIENT) as client:
        token = register(client)
        body = client.get("/api/v1/devices/provisioning", headers=bearer(token)).json()

    assert body["access"] == {"client_id": ACCESS_ID, "client_secret": ACCESS_SECRET}
