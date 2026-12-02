"""Accept as new (#381): a spool bought in a rush and put straight into the AMS. Review records
a Received just before the AMS's flagged Opened and accepts the flag, so the spool counts as
known full; it takes an optional spool price, and undoing the Received leaves the spool as plain
Accept would."""

from datetime import UTC, datetime, timedelta
from typing import Any

import pytest
from api_helpers import CSRF, admin, scan, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session
from test_shopping_list import LIST
from test_shopping_list_by_hand import _items

from rollcall.db.models import Printer, Product
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role
from rollcall.printer.report import TrayReport
from rollcall.services.ams import ingest

SEEN = datetime(2026, 3, 2, 9, 30, tzinfo=UTC)


@pytest.fixture
def editor(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.EDITOR, username="editor")


def _seen_by_ams(db: Session, pct: int | None = 40) -> int:
    """A spool the AMS saw first; the ID of its flagged Opened is in Review."""
    uid = SyntheticTag().tray_uid.hex().upper()
    printer = db.scalar(select(Printer)) or Printer(
        name="P1S", serial="01P00A000000001", host="192.168.1.40"
    )
    db.add(printer)
    ingest(db, printer, [TrayReport(0, 0, uid, "GFA00", "PLA", "PLA Basic", "000000FF", pct)], SEEN)
    db.commit()
    [slot] = printer.slots
    assert slot.spool_id is not None
    return slot.spool_id


def _opened(user: TestClient, spool_id: int) -> dict[str, Any]:
    """The spool's flagged event in Review."""
    flagged = user.get("/api/v1/review").json()["flagged_events"]
    [opened] = [e for e in flagged if e["spool_id"] == spool_id]
    return opened


def _accept_as_new(user: TestClient, event_id: str, body: dict | None = None, **kw: Any) -> Any:
    return user.post(
        f"/api/v1/review/events/{event_id}/accept-as-new",
        json=body or {},
        headers=kw.get("headers", CSRF),
    )


def _spool(user: TestClient, spool_id: int) -> dict[str, Any]:
    return user.get(f"/api/v1/spools/{spool_id}").json()


def test_review_offers_accept_as_new_only_on_the_ams_opened_of_a_spool_it_saw_first(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool_id = _seen_by_ams(db)
    scan(client, token, SyntheticTag(), "empty")  # flagged, but scanned

    flagged = editor.get("/api/v1/review").json()["flagged_events"]

    offered = {(e["source"], e["type"]): e["can_accept_as_new"] for e in flagged}
    assert offered == {("ams", "opened"): True, ("scanner", "empty"): False}
    assert [e["spool_id"] for e in flagged if e["can_accept_as_new"]] == [spool_id]


def test_accept_as_new_records_a_received_just_before_the_opened_and_accepts_it(
    editor: TestClient, db: Session
) -> None:
    spool_id = _seen_by_ams(db)
    opened = _opened(editor, spool_id)

    response = _accept_as_new(editor, opened["id"])

    assert response.status_code == 200, response.text
    received = response.json()
    assert (received["type"], received["source"], received["username"]) == (
        "received",
        "ui",
        "editor",
    )
    assert received["flagged"] is False
    assert editor.get("/api/v1/review").json()["flagged_events"] == []
    spool = _spool(editor, spool_id)
    assert spool["state"] == "open"
    assert datetime.fromisoformat(spool["opened_at"]) == SEEN
    assert datetime.fromisoformat(spool["received_at"]) == SEEN - timedelta(seconds=1)
    # Newest recorded first; replay puts the Received before the AMS's Opened, now accepted.
    timeline = [(e["type"], e["source"], e["reviewed_by"]) for e in spool["events"]]
    assert timeline == [("received", "ui", None), ("opened", "ams", "editor")]
    assert [e["can_accept_as_new"] for e in spool["events"]] == [False, False]


def test_accept_as_new_keeps_the_ams_figure_for_grams_left(editor: TestClient, db: Session) -> None:
    spool_id = _seen_by_ams(db, pct=40)

    response = _accept_as_new(editor, _opened(editor, spool_id)["id"])

    assert response.status_code == 200, response.text
    spool = _spool(editor, spool_id)
    assert (spool["net_weight_g"], spool["grams_left_g"]) == (1000, 400)


def test_a_spool_accepted_as_new_counts_once_as_an_arrival_toward_on_order(
    editor: TestClient, db: Session
) -> None:
    black = Product(
        material_id="GFA00",
        filament_type="PLA",
        color_rgba="000000FF",
        display_name="Black",
        provisional=True,
    )
    db.add(black)
    db.commit()
    editor.put(f"{LIST}/items/{black.id}/on-order", json={"on_order": 2}, headers=CSRF)
    spool_id = _seen_by_ams(db)
    assert _spool(editor, spool_id)["product"]["id"] == black.id

    received = _accept_as_new(editor, _opened(editor, spool_id)["id"]).json()

    [item] = _items(editor.get(LIST).json())
    assert item["on_order"] == 1
    editor.post(f"/api/v1/events/{received['id']}/revert", headers=CSRF)
    [item] = _items(editor.get(LIST).json())
    assert item["on_order"] == 1


def test_accept_as_new_sets_the_spool_price_when_one_is_given(
    editor: TestClient, db: Session
) -> None:
    priced = _seen_by_ams(db)
    _accept_as_new(editor, _opened(editor, priced)["id"], {"spool_price_minor": 2499})
    unpriced = _seen_by_ams(db)
    _accept_as_new(editor, _opened(editor, unpriced)["id"], {"spool_price_minor": None})

    assert _spool(editor, priced)["spool_price_minor"] == 2499
    assert _spool(editor, unpriced)["spool_price_minor"] is None


@pytest.mark.parametrize("price", [-1, 10_000_001, 24.99, "2499"])
def test_a_bad_price_is_refused_and_changes_nothing(
    editor: TestClient, db: Session, price: object
) -> None:
    spool_id = _seen_by_ams(db)
    opened = _opened(editor, spool_id)

    response = _accept_as_new(editor, opened["id"], {"spool_price_minor": price})

    assert response.status_code == 422
    assert _opened(editor, spool_id)["id"] == opened["id"]
    assert [e["type"] for e in _spool(editor, spool_id)["events"]] == ["opened"]


def test_undoing_the_received_leaves_the_spool_as_plain_accept_would(
    editor: TestClient, db: Session
) -> None:
    spool_id = _seen_by_ams(db)
    received = _accept_as_new(editor, _opened(editor, spool_id)["id"]).json()

    response = editor.post(f"/api/v1/events/{received['id']}/revert", headers=CSRF)

    assert response.status_code == 200, response.text
    spool = _spool(editor, spool_id)
    assert (spool["state"], spool["grams_left_g"]) == ("open", 400)
    assert datetime.fromisoformat(spool["received_at"]) == SEEN
    assert editor.get("/api/v1/review").json()["flagged_events"] == []
    opened = next(e for e in spool["events"] if e["type"] == "opened")
    assert (opened["reviewed_by"], opened["can_accept_as_new"]) == ("editor", True)


def test_accept_as_new_is_refused_for_any_other_event(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    scanned = scan(client, token, SyntheticTag(), "empty")["event_id"]  # flagged, but scanned
    once = _opened(editor, _seen_by_ams(db))["id"]
    _accept_as_new(editor, once)  # the Opened is no longer the spool's first event
    undone = _opened(editor, _seen_by_ams(db))["id"]
    client.post(f"/api/v1/events/{undone}/revert", headers=admin())

    for event_id in (scanned, once, undone):
        assert _accept_as_new(editor, event_id).status_code == 409
    missing = "00000000-0000-4000-8000-000000000000"
    assert _accept_as_new(editor, missing).status_code == 404


def test_viewers_cannot_accept_as_new(app: FastAPI, editor: TestClient, db: Session) -> None:
    viewer = signed_in(app, Role.VIEWER, username="viewer")
    spool_id = _seen_by_ams(db)

    assert _accept_as_new(viewer, _opened(editor, spool_id)["id"]).status_code == 403
    assert [e["type"] for e in _spool(editor, spool_id)["events"]] == ["opened"]


def test_the_admin_token_can_accept_as_new(
    client: TestClient, editor: TestClient, db: Session
) -> None:
    spool_id = _seen_by_ams(db)

    response = _accept_as_new(client, _opened(editor, spool_id)["id"], headers=admin())

    assert response.status_code == 200, response.text
    assert (response.json()["source"], response.json()["token_name"]) == ("ui", "a token")
    assert editor.get("/api/v1/review").json()["flagged_events"] == []
