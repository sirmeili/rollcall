"""The Store address: the Bambu store that Find in store searches. A saved one
is used at once."""

from api_helpers import save_settings, shown_catalog
from fastapi.testclient import TestClient


def store_address(client: TestClient) -> str:
    return shown_catalog(client)["store_address"]


def test_the_store_address_defaults_to_the_us_store(client: TestClient) -> None:
    assert store_address(client) == "https://us.store.bambulab.com"


def test_a_saved_store_address_is_used_at_once_without_its_trailing_slash(
    client: TestClient,
) -> None:
    save_settings(client, {"store_address": "https://eu.store.bambulab.com/"})

    assert store_address(client) == "https://eu.store.bambulab.com"
