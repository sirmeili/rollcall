"""The rules a request's fields and filament choices follow."""

from collections.abc import Callable
from dataclasses import replace
from datetime import UTC, date, datetime
from typing import Any
from zoneinfo import ZoneInfo

import pytest
from api_helpers import CSRF, admin, scan, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import (
    BLACK,
    GRADIENT,
    JADE_WHITE,
    REQUESTS,
    app_today,
    person,
    request_body,
    stock,
    submit,
    submitted,
)

from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role
from rollcall.print_requests.interface import Clock

# 23:30 on 4 March in New York, which is already 5 March in UTC.
LATE_EVENING = datetime(2026, 3, 5, 4, 30, tzinfo=UTC)


class _StoppedClock(Clock):
    """The server's clock stopped at `at`, judging today in the app's time zone."""

    def __init__(self, at: datetime, time_zone: Callable[[], str]) -> None:
        super().__init__(time_zone)
        self._at = at
        self._zone = time_zone

    def now(self) -> datetime:
        return self._at

    def today(self) -> date:
        return self._at.astimezone(ZoneInfo(self._zone())).date()


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


def problems(response: Any) -> dict[str, str]:
    assert response.status_code == 422, response.text
    return response.json()["detail"]["problems"]


def test_every_mistake_is_reported_together(app: FastAPI, sam: TestClient) -> None:
    yesterday = app_today(app, -1).isoformat()

    found = problems(
        submit(
            sam,
            title="   ",
            quantity=0,
            needed_by=yesterday,
            link="ftp://example.com/model.stl",
            choices=[{"product_id": 999}],
        )
    )

    assert set(found) == {"title", "quantity", "needed_by", "link", "choices"}


@pytest.mark.parametrize("quantity", [0, 101, -3])
def test_quantity_is_1_to_100(sam: TestClient, quantity: int) -> None:
    assert "quantity" in problems(submit(sam, quantity=quantity))


@pytest.mark.parametrize("quantity", [1, 100])
def test_quantity_limits_are_allowed(sam: TestClient, quantity: int) -> None:
    assert submit(sam, quantity=quantity).status_code == 201


def test_today_is_a_valid_needed_by_date(app: FastAPI, sam: TestClient) -> None:
    assert submit(sam, needed_by=app_today(app).isoformat()).status_code == 201


def test_late_in_the_evening_today_is_the_date_in_the_apps_time_zone(
    app: FastAPI, sam: TestClient
) -> None:
    boss = signed_in(app, Role.ADMIN)
    new_york = {"values": {"tz": "America/New_York"}}
    assert boss.put("/api/v1/settings/general", json=new_york, headers=CSRF).status_code == 200
    clock = _StoppedClock(LATE_EVENING, app.state.settings_store.time_zone)
    app.state.print_requests = replace(app.state.print_requests, clock=clock)

    assert submit(sam, needed_by="2026-03-04").status_code == 201
    assert "needed_by" in problems(submit(sam, needed_by="2026-03-03"))


@pytest.mark.parametrize(
    "link",
    ["javascript:alert(1)", "makerworld.com/models/1", "https://", "file:///etc/passwd"],
)
def test_a_link_must_be_an_absolute_http_or_https_url(sam: TestClient, link: str) -> None:
    assert "link" in problems(submit(sam, link=link))


@pytest.mark.parametrize("link", ["http://example.com/a", "HTTPS://www.printables.com/model/1"])
def test_http_and_https_links_are_accepted(sam: TestClient, link: str) -> None:
    assert submitted(sam, link=link)["link"] == link


@pytest.mark.parametrize(("field", "size"), [("title", 121), ("notes", 2001), ("link", 2001)])
def test_lengths_are_limited(sam: TestClient, field: str, size: int) -> None:
    value = "https://e.com/" + "a" * (size - 14) if field == "link" else "a" * size

    assert submit(sam, **{field: value}).status_code == 422


def test_a_choice_note_is_up_to_80_characters(sam: TestClient) -> None:
    long = [{"catalog_color": JADE_WHITE, "note": "a" * 81}]
    fits = [{"catalog_color": JADE_WHITE, "note": "a" * 80}]

    assert submit(sam, choices=long).status_code == 422
    assert submit(sam, choices=fits).status_code == 201


def test_with_no_file_and_no_link_the_notes_must_say_where_the_model_is(sam: TestClient) -> None:
    assert "notes" in problems(submit(sam, link=None, notes="  "))
    assert submit(sam, link=None, notes="On the USB stick").status_code == 201


def test_a_request_needs_a_filament_choice(sam: TestClient) -> None:
    assert "choices" in problems(submit(sam, choices=[]))


def test_a_choice_is_a_product_or_a_catalog_color_not_both(sam: TestClient) -> None:
    both = [{"product_id": 1, "catalog_color": JADE_WHITE}]

    assert submit(sam, choices=both).status_code == 422
    assert submit(sam, choices=[{"note": "neither"}]).status_code == 422


def test_an_out_of_stock_product_cannot_be_chosen(
    sam: TestClient, client: TestClient, token: str
) -> None:
    emptied_product = stock(client, token, "FF6A13FF", "PLA", "received", "opened", "empty")

    assert "choices" in problems(submit(sam, choices=[{"product_id": emptied_product}]))


def test_an_unknown_catalog_color_cannot_be_chosen(sam: TestClient) -> None:
    assert "choices" in problems(submit(sam, choices=[{"catalog_color": "not-a-color"}]))


def test_choices_are_shown_with_stock_and_similar_colors(
    sam: TestClient, client: TestClient, token: str
) -> None:
    black_pla = stock(client, token, "000000FF", "PLA", "received")
    stock(client, token, "000000FF", "PETG", "received", "opened")
    body = request_body(
        choices=[
            {"product_id": black_pla, "note": "body"},
            {"catalog_color": BLACK},
            {"catalog_color": GRADIENT},
        ]
    )

    product, black, gradient = submitted(sam, **body)["choices"]

    assert (product["kind"], product["material"], product["sealed"], product["open"]) == (
        "product",
        "PLA",
        1,
        0,
    )
    assert (product["note"], product["hexes"]) == ("body", ["000000"])
    assert (black["kind"], black["name"], black["color_name"], black["line"]) == (
        "catalog_color",
        "Black PLA Basic",
        "Black",
        "PLA Basic",
    )
    assert black["in_catalog"] is True
    assert [(s["material"], s["different_material"]) for s in black["similar"]] == [
        ("PLA", False),
        ("PETG", True),
    ]
    assert gradient["multi_color"] is True
    assert gradient["similar"] == []


def test_the_detail_carries_the_store_for_find_in_store(sam: TestClient) -> None:
    assert submitted(sam)["store_address"] == "https://us.store.bambulab.com"


def test_a_choice_keeps_its_product_after_its_spools_are_empty(
    sam: TestClient, client: TestClient, token: str
) -> None:
    tag = SyntheticTag(color_rgba="C12E1FFF", material_id="GFRED", variant_id="RED-C1")
    product = scan(client, token, tag, "received")["product"]["id"]
    created = submitted(sam, choices=[{"product_id": product}])
    scan(client, token, tag, "opened")
    scan(client, token, tag, "empty")

    [choice] = sam.get(f"{REQUESTS}/{created['id']}").json()["choices"]

    assert (choice["product_id"], choice["sealed"], choice["open"]) == (product, 0, 0)


def test_the_tokens_cannot_submit(client: TestClient) -> None:
    response = client.post(REQUESTS, json=request_body(), headers={**admin(), **CSRF})

    assert response.status_code == 403
