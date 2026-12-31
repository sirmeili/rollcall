"""422 answers say where and what is wrong, never the value sent, which may be a secret."""

from api_helpers import ADMIN_TOKEN, BASE_URL, LAN_CLIENT, admin
from fastapi.testclient import TestClient
from pydantic import SecretStr

from rollcall.config import PrinterConfig, Settings
from rollcall.main import create_app

SECRET = "s3cret-value-"  # noqa: S105 - test value


def test_printers_in_env_are_added_at_start(db_url: str) -> None:
    # Port 1 on this machine refuses at once, so the real link fails fast in the background.
    seeded = PrinterConfig(
        name="Env P1S", host="127.0.0.1", port=1, serial="ENV1", access_code=SecretStr(SECRET)
    )
    settings = Settings(
        database_url=db_url, admin_token=ADMIN_TOKEN, printers=[seeded], _env_file=None
    )
    with TestClient(create_app(settings), base_url=BASE_URL, client=LAN_CLIENT) as client:
        [printer] = client.get("/api/v1/printers", headers=admin()).json()
    assert (printer["name"], printer["serial"], printer["access_code_set"]) == (
        "Env P1S",
        "ENV1",
        True,
    )
    assert printer["configured"] is True
    assert SECRET not in str(printer)
