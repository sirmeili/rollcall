"""The Python server behind the Rust front door (ADR-0034): it takes the client's address from
the front door's private header, and then answers as it does when it listens itself."""

import copy
from datetime import UTC, datetime, timedelta

import pytest
import uvicorn
from fastapi.testclient import TestClient
from starlette.requests import HTTPConnection

from rollcall import front_door, main
from rollcall.config import Settings
from rollcall.front_door import EMAIL_PATH, HOME_ASSISTANT_PATH, PEER_HEADER, behind_front_door
from rollcall.mail.sender import Failure
from rollcall.net import client_ip, is_trusted

PROXY = "192.168.1.5"
LAN = "192.168.1.20"
OUTSIDE = "203.0.113.7"

Headers = list[tuple[bytes, bytes]]


class Recorder:
    """An app that keeps the scope of the last request it was given."""

    scope: dict

    async def __call__(self, scope, receive, send) -> None:
        self.scope = scope


def _scope(headers: Headers, client: tuple[str, int] | None, server: tuple) -> dict:
    return {
        "type": "http",
        "scheme": "http",
        "path": "/",
        "query_string": b"",
        "headers": [(b"host", b"rollcall.lan"), *headers],
        "client": client,
        "server": server,
    }


async def _unused(*_: object) -> None:
    raise AssertionError("the recorder neither receives nor sends")


async def _through_the_front_door(peer_headers: Headers, headers: Headers) -> dict:
    """The scope the app sees for a request over the Unix socket, where uvicorn has no peer."""
    app = Recorder()
    scope = _scope([*headers, *peer_headers], None, ("/tmp/rollcall/server.sock", None))  # noqa: S108
    await behind_front_door(app)(scope, _unused, _unused)
    return app.scope


async def _listening_itself(peer: str, headers: Headers) -> dict:
    """The scope the app sees when uvicorn listens on the port, with its own proxy handling."""
    app = Recorder()
    config = uvicorn.Config(app, log_config=None)
    config.load()
    await config.loaded_app(_scope(headers, (peer, 1234), ("172.18.0.2", 8000)), _unused, _unused)
    return app.scope


def _peer(value: str) -> Headers:
    return [(PEER_HEADER, value.encode())]


def _settings(proxies: str) -> Settings:
    return Settings(database_url="sqlite://", forwarded_allow_ips=proxies, _env_file=None)


FORWARDED: list[Headers] = [
    [],
    [(b"x-forwarded-for", OUTSIDE.encode()), (b"x-forwarded-proto", b"https")],
    [(b"x-forwarded-for", LAN.encode())],
    [(b"x-forwarded-for", f"{LAN}, {OUTSIDE}".encode())],
    [(b"x-forwarded-for", LAN.encode()), (b"x-forwarded-for", OUTSIDE.encode())],
    [(b"x-forwarded-for", OUTSIDE.encode()), (b"x-forwarded-for", LAN.encode())],
    [(b"x-forwarded-for", f"{OUTSIDE}, junk".encode())],
    [(b"x-forwarded-for", b"")],
    [(b"x-forwarded-for", f"{PROXY}, {PROXY}".encode())],
    [(b"x-forwarded-proto", b"http"), (b"x-forwarded-proto", b"https")],
    [(b"x-forwarded-proto", b"https, http")],
]


@pytest.mark.anyio
@pytest.mark.parametrize("headers", FORWARDED)
@pytest.mark.parametrize("peer", [LAN, OUTSIDE, PROXY, "127.0.0.1", "::1"])
@pytest.mark.parametrize("proxies", [None, "", PROXY, f"{PROXY}/32, 127.0.0.1"])
async def test_a_client_gets_the_same_treatment_as_without_the_front_door(
    proxies: str | None, peer: str, headers: Headers, monkeypatch: pytest.MonkeyPatch
) -> None:
    # uvicorn reads the setting from the environment, and the app from its settings.
    monkeypatch.delenv("FORWARDED_ALLOW_IPS", raising=False)
    if proxies is not None:
        monkeypatch.setenv("FORWARDED_ALLOW_IPS", proxies)

    direct = await _listening_itself(peer, copy.copy(headers))
    forwarded = await _through_the_front_door(_peer(f"{peer} 1234"), copy.copy(headers))

    assert forwarded["client"] == direct["client"]
    assert forwarded["scheme"] == direct["scheme"]
    assert forwarded["headers"] == direct["headers"]
    settings = _settings(proxies or "")
    before, after = HTTPConnection(direct), HTTPConnection(forwarded)
    assert client_ip(after, settings) == client_ip(before, settings)
    assert is_trusted(after, settings) == is_trusted(before, settings)


@pytest.mark.anyio
@pytest.mark.parametrize(
    "peer_headers",
    [
        [],
        _peer(""),
        _peer(LAN),
        _peer("testclient 1234"),
        _peer(f"{LAN} port"),
        _peer(f"{LAN} 1234 5678"),
        [(PEER_HEADER, b"\xff\xfe 1234")],
        _peer(f"{LAN} 1234") * 2,
    ],
)
async def test_a_request_without_one_clear_address_is_not_on_the_lan(
    peer_headers: Headers, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FORWARDED_ALLOW_IPS", PROXY)

    scope = await _through_the_front_door(peer_headers, [(b"x-forwarded-for", LAN.encode())])

    assert scope["client"] is None
    assert not is_trusted(HTTPConnection(scope), _settings(PROXY))
    assert PEER_HEADER not in dict(scope["headers"])


@pytest.mark.anyio
async def test_the_socket_path_is_not_taken_for_the_servers_address() -> None:
    scope = await _through_the_front_door(_peer(f"{LAN} 1234"), [])

    assert scope["server"] is None


def _with_a_token(client: TestClient, peer: str) -> int:
    """A token is accepted only on the LAN (ADR-0006)."""
    headers = {PEER_HEADER.decode(): f"{peer} 1234", "Authorization": "Bearer test-admin-token"}
    return client.get("/api/v1/printers", headers=headers).status_code


@pytest.mark.parametrize(("peer", "status"), [(LAN, 200), (OUTSIDE, 403)])
def test_the_real_app_starts_behind_the_front_door(
    peer: str, status: int, db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)
    monkeypatch.setenv("ADMIN_TOKEN", "test-admin-token")

    with TestClient(front_door.create_app()) as client:
        assert _with_a_token(client, peer) == status


def test_the_header_is_ignored_when_the_server_listens_itself(
    db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)
    monkeypatch.setenv("ADMIN_TOKEN", "test-admin-token")

    with TestClient(main.create_app(), client=(OUTSIDE, 1234)) as client:
        assert _with_a_token(client, LAN) == 403


def _home_assistant(client: TestClient, headers: dict[str, str]) -> tuple[int, object]:
    response = client.get(HOME_ASSISTANT_PATH, headers=headers)
    return response.status_code, response.json()


def test_the_front_door_is_told_the_state_of_the_home_assistant_links(
    db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)
    with TestClient(front_door.create_app()) as client:
        assert _home_assistant(client, {}) == (200, {"mqtt": "off", "events": "off"})

    monkeypatch.setenv("HA_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("HA_TOKEN", "a-token")
    with TestClient(front_door.create_app()) as client:
        assert _home_assistant(client, {}) == (200, {"mqtt": "off", "events": "ready"})


def test_the_front_door_is_told_when_the_last_emails_were_sent(
    db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)
    at = datetime(2026, 11, 1, 9, tzinfo=UTC)
    app = front_door.create_app()
    with TestClient(app) as client:
        assert client.get(EMAIL_PATH).json() == {"last_success": None, "last_failure": None}

        mail = app.rollcall.state.mail
        mail.last_success = at
        mail.last_failure = Failure(at + timedelta(microseconds=5), "It closed the connection.")
        told = client.get(EMAIL_PATH).json()

    assert told == {
        "last_success": "2026-11-01T09:00:00Z",
        "last_failure": {
            "at": "2026-11-01T09:00:00.000005Z",
            "message": "It closed the connection.",
        },
    }


@pytest.mark.parametrize("path", [HOME_ASSISTANT_PATH, EMAIL_PATH])
@pytest.mark.parametrize("peer", [f"{LAN} 1234", ""])
def test_a_client_is_not_told_what_the_front_door_is(
    path: str, peer: str, db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)

    with TestClient(front_door.create_app()) as client:
        response = client.get(path, headers={PEER_HEADER.decode(): peer})

    assert (response.status_code, response.json()) == (404, {"detail": "Not Found"})
