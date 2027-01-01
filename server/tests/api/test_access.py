"""Security suite: the security headers and the RollCall header on every answer. The rest is the
Rust front door's, in `server-rs/tests/reading.rs` and `writing.rs`, now that the MCP endpoint is
the only route here."""

from api_helpers import (
    INTERNET_CLIENT,
    admin,
    browser,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient

# --- Headers -------------------------------------------------------------------------------


def test_security_headers_are_on_every_response(client: TestClient) -> None:
    for response in (
        client.get("/mcp", headers=admin()),
        client.get("/mcp"),
        client.post("/mcp", content=b"x" * 20_000),
    ):
        headers = response.headers
        assert headers["x-frame-options"] == "DENY"
        assert headers["x-content-type-options"] == "nosniff"
        assert headers["referrer-policy"] == "no-referrer"
        assert "frame-ancestors 'none'" in headers["content-security-policy"]
        assert "script-src 'self';" in headers["content-security-policy"]


def test_every_response_says_it_is_rollcall(app: FastAPI, client: TestClient) -> None:
    for response in (
        client.get("/mcp"),
        client.post("/mcp", content=b"x" * 20_000),
        client.get("/api/v1/no-such-route"),
        browser(app, INTERNET_CLIENT).post("/api/v1/scans", headers=admin()),
    ):
        assert response.headers["x-rollcall"] == "1"
