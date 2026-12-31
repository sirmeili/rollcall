"""Firebase set in `.env` with a key that isn't one. The front door serves the settings
themselves (`server-rs/tests/settings.rs`)."""

from api_helpers import ADMIN_TOKEN, BASE_URL, LAN_CLIENT, signed_in
from fake_push_outbox import FIREBASE, FakePushOutbox
from fastapi.testclient import TestClient
from pydantic import SecretStr

from rollcall.config import Settings
from rollcall.domain.enums import Role
from rollcall.main import create_app


def test_a_bad_key_from_env_leaves_firebase_off(db_url: str) -> None:
    settings = Settings(
        database_url=db_url,
        admin_token=ADMIN_TOKEN,
        **FIREBASE,
        firebase_service_account=SecretStr('{"type": "service_account"}'),
        _env_file=None,
    )
    app = create_app(settings, push_transport=FakePushOutbox())
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT):
        user = signed_in(app, Role.VIEWER)

        assert user.get("/api/v1/push/config").json()["firebase"] is None
