"""Stats (#384): how long spools stay open. Per product, the median days from Opened to Empty
over its spools emptied in the range, with how many spools that is; and the spools Open now,
oldest first, with days open.

Spools are opened and emptied by scans and by hand through the API, the way the household
records them. Days are calendar days in TZ."""

from datetime import UTC, datetime
from typing import Any

import pytest
from api_helpers import admin, scan, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient

from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role

STATS = "/api/v1/stats"
HALF_YEAR = {"from": "2026-01-01", "to": "2026-06-30", "group": "month"}
BLACK = SyntheticTag()
WHITE = SyntheticTag(variant_id="A00-W01", color_rgba="FFFFFFFF")


def at(day: str, hour: int = 12) -> datetime:
    return datetime.fromisoformat(day).replace(hour=hour, tzinfo=UTC)


@pytest.fixture
def viewer(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.VIEWER, username="viewer")


def like(tag: SyntheticTag) -> SyntheticTag:
    """Another spool of the same product."""
    return SyntheticTag(variant_id=tag.variant_id, color_rgba=tag.color_rgba)


def opened(client: TestClient, token: str, day: str, tag: SyntheticTag | None = None) -> int:
    """A spool scanned as Opened on `day`."""
    return scan(client, token, tag or like(BLACK), "opened", scanned_at=at(day))["spool"]["id"]


def record(client: TestClient, spool_id: int, action: str, day: str, hour: int = 12) -> str:
    """Record an event by hand; the event's ID."""
    response = client.post(
        f"/api/v1/spools/{spool_id}/events",
        json={"action": action, "occurred_at": at(day, hour).isoformat()},
        headers=admin(),
    )
    assert response.status_code == 200, response.text
    return response.json()["event"]["id"]


def undo(client: TestClient, event_id: str) -> None:
    response = client.post(f"/api/v1/events/{event_id}/revert", headers=admin())
    assert response.status_code == 200, response.text


def stats(user: TestClient, params: dict[str, str] | None = None) -> dict[str, Any]:
    response = user.get(STATS, params=HALF_YEAR if params is None else params)
    assert response.status_code == 200, response.text
    return response.json()


def medians(found: dict[str, Any]) -> list[tuple[str, float, int]]:
    """Each product's name, median days open and spool count, as listed."""
    return [
        (d["product"]["display_name"], d["median_days"], d["spools"])
        for d in found["open_durations"]
    ]


def product_name(user: TestClient, spool_id: int) -> str:
    return user.get(f"/api/v1/spools/{spool_id}").json()["product"]["display_name"]


# --- Median days from Opened to Empty ------------------------------------------------------------


def test_each_product_gets_the_median_days_open_of_its_spools_emptied_in_the_range(
    client: TestClient, token: str, viewer: TestClient
) -> None:
    black = opened(client, token, "2026-02-01")
    record(client, black, "empty", "2026-02-11")
    record(client, opened(client, token, "2026-02-01"), "empty", "2026-03-03")
    white = opened(client, token, "2026-03-01", like(WHITE))
    record(client, white, "empty", "2026-03-08")
    # Emptied after the range: left out.
    record(client, opened(client, token, "2026-06-01"), "empty", "2026-07-02")
    # Still Open: left out.
    opened(client, token, "2026-01-10")

    found = stats(viewer)

    black_name = product_name(viewer, black)
    white_name = product_name(viewer, white)
    assert sorted(medians(found)) == sorted([(black_name, 20.0, 2), (white_name, 7.0, 1)])


def test_the_median_of_an_odd_count_is_the_middle_spool(
    client: TestClient, token: str, viewer: TestClient
) -> None:
    for days in ("2026-02-04", "2026-02-21", "2026-02-06"):
        record(client, opened(client, token, "2026-02-01"), "empty", days)

    [(_, median, count)] = medians(stats(viewer))

    assert (median, count) == (5.0, 3)


def test_days_open_are_calendar_days_in_the_time_zone(
    client: TestClient, token: str, viewer: TestClient
) -> None:
    response = client.put(
        "/api/v1/settings/general", json={"values": {"tz": "America/New_York"}}, headers=admin()
    )
    assert response.status_code == 200, response.text
    # 23:00 on 1 February in New York, and 01:00 on 3 February: two days, though 26 hours.
    spool = scan(client, token, like(BLACK), "opened", scanned_at=at("2026-02-02", 4))
    record(client, spool["spool"]["id"], "empty", "2026-02-03", hour=6)

    [(_, median, _)] = medians(stats(viewer))

    assert median == 2.0


def test_undone_events_are_ignored(client: TestClient, token: str, viewer: TestClient) -> None:
    spool = scan(client, token, like(BLACK), "received", scanned_at=at("2026-02-01"))["spool"]
    mistaken = record(client, spool["id"], "opened", "2026-02-02")
    undo(client, mistaken)
    record(client, spool["id"], "opened", "2026-02-10")
    record(client, spool["id"], "empty", "2026-02-15")
    other = opened(client, token, "2026-02-01")
    undo(client, record(client, other, "empty", "2026-03-01"))

    [(_, median, count)] = medians(stats(viewer))

    assert (median, count) == (5.0, 1)


def test_no_spools_emptied_in_the_range_means_no_durations(viewer: TestClient) -> None:
    assert stats(viewer)["open_durations"] == []


# --- Spools Open now ------------------------------------------------------------------------------


def test_the_spools_open_now_are_listed_oldest_first_with_days_open(
    client: TestClient, token: str, viewer: TestClient
) -> None:
    newer = opened(client, token, "2026-03-15", like(WHITE))
    older = opened(client, token, "2026-02-01")
    record(client, opened(client, token, "2026-01-01"), "empty", "2026-01-20")
    today = datetime.now(UTC).date()

    found = stats(viewer)

    assert [(s["spool_id"], s["days_open"]) for s in found["open_now"]] == [
        (older, (today - at("2026-02-01").date()).days),
        (newer, (today - at("2026-03-15").date()).days),
    ]
    first = found["open_now"][0]
    assert first["product"]["display_name"] == product_name(viewer, older)
    assert first["opened_at"] == "2026-02-01T12:00:00Z"


def test_the_spools_open_now_dont_depend_on_the_range(
    client: TestClient, token: str, viewer: TestClient
) -> None:
    spool = opened(client, token, "2025-03-01")

    found = stats(viewer, {"from": "2026-01-01", "to": "2026-01-31", "group": "day"})

    assert [s["spool_id"] for s in found["open_now"]] == [spool]
