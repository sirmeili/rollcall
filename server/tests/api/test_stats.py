"""Stats (#379): grams used and spools emptied per day, week or month in TZ, with each spool's
print jobs reconciled to what it held when tracking began once it is Empty (ADR-0029).

Spools and their events come from scans, the AMS and the web app; print jobs are set up as
rows, the way the printer link leaves them, and corrected by hand through the API."""

from datetime import UTC, date, datetime, timedelta
from typing import Any
from zoneinfo import ZoneInfo

import pytest
from api_helpers import CSRF, admin, bearer, scan, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Printer
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import PrintJobResult, Role
from rollcall.printer.report import TrayReport
from rollcall.services.ams import ingest

STATS = "/api/v1/stats"
HALF_YEAR = {"from": "2026-01-01", "to": "2026-06-30", "group": "month"}


def at(day: str, hour: int = 12) -> datetime:
    return datetime.fromisoformat(day).replace(hour=hour, tzinfo=UTC)


@pytest.fixture
def viewer(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.VIEWER, username="viewer")


@pytest.fixture
def editor(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.EDITOR, username="editor")


# --- Setting up spools and jobs ----------------------------------------------------------------


def received(client: TestClient, token: str, day: str = "2026-01-05", weight: int = 1000) -> int:
    """A spool scanned as Received: known full."""
    tag = SyntheticTag(spool_weight_g=weight)
    return scan(client, token, tag, "received", scanned_at=at(day))["spool"]["id"]


def seen_by_ams(db: Session, pct: int | None, day: str = "2026-01-05") -> int:
    """A spool the AMS saw first, at `pct` remaining (None: it didn't say)."""
    uid = SyntheticTag().tray_uid.hex().upper()
    printer = db.scalar(select(Printer)) or Printer(
        name="P1S", serial="01P00A000000001", host="192.168.1.40"
    )
    db.add(printer)
    ingest(
        db, printer, [TrayReport(0, 0, uid, "GFA00", "PLA", "PLA Basic", "000000FF", pct)], at(day)
    )
    db.commit()
    [slot] = printer.slots
    assert slot.spool_id is not None
    return slot.spool_id


def job(
    db: Session,
    spool_id: int,
    ended: datetime | None,
    *,
    ams_g: int | None = None,
    estimate_g: int | None = None,
    start_pct: int | None = None,
    result: PrintJobResult | None = PrintJobResult.FINISHED,
) -> int:
    """A print job that used the spool and ended at `ended` (None: still running)."""
    start = (ended or datetime.now(UTC)) - timedelta(hours=1)
    printed = PrintJob(
        printer_name="P1S",
        task_id=f"task-{start.timestamp()}-{spool_id}",
        name="Cable clip",
        started_at=start,
        ended_at=ended,
        result=result if ended is not None else None,
    )
    printed.slots.append(
        PrintJobSlot(
            ams_index=0,
            tray_index=0,
            spool_id=spool_id,
            start_pct=start_pct,
            ams_g=ams_g,
            estimate_g=estimate_g,
        )
    )
    db.add(printed)
    db.commit()
    return printed.id


def correct(editor: TestClient, job_id: int, spool_id: int, grams: int) -> None:
    response = editor.put(
        f"/api/v1/print-jobs/{job_id}/usage/{spool_id}", json={"grams": grams}, headers=CSRF
    )
    assert response.status_code == 200, response.text


def empty(client: TestClient, spool_id: int, day: str) -> str:
    """Record the spool Empty by hand; the event's ID."""
    response = client.post(
        f"/api/v1/spools/{spool_id}/events",
        json={"action": "empty", "occurred_at": at(day).isoformat()},
        headers=admin(),
    )
    assert response.status_code == 200, response.text
    return response.json()["event"]["id"]


def stats(user: TestClient, params: dict[str, str] | None = None) -> dict[str, Any]:
    response = user.get(STATS, params=HALF_YEAR if params is None else params)
    assert response.status_code == 200, response.text
    return response.json()


def used(found: dict[str, Any]) -> dict[str, tuple[int, bool]]:
    """Each period's grams used and whether it is provisional, by its start."""
    return {
        p["start"]: (p["grams_used"]["grams"], p["grams_used"]["provisional"])
        for p in found["periods"]
    }


def emptied(found: dict[str, Any]) -> dict[str, int]:
    return {p["start"]: p["spools_emptied"] for p in found["periods"]}


NOTHING = (0, False)


# --- Grams used and spools emptied ------------------------------------------------------------


def test_stats_list_every_period_of_the_range_with_its_grams_used(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    spool = received(client, token)
    job(db, spool, at("2026-03-10"), ams_g=300)
    job(db, spool, at("2026-04-05"), estimate_g=500)

    found = stats(viewer)

    assert (found["from"], found["to"], found["group"]) == ("2026-01-01", "2026-06-30", "month")
    # The spool is still Open: its jobs' figures are provisional.
    assert used(found) == {
        "2026-01-01": NOTHING,
        "2026-02-01": NOTHING,
        "2026-03-01": (300, True),
        "2026-04-01": (500, True),
        "2026-05-01": NOTHING,
        "2026-06-01": NOTHING,
    }
    assert found["grams_used"] == {"grams": 800, "provisional": True}
    assert found["spools_emptied"] == 0


def test_a_running_job_doesnt_count_and_a_failed_one_does(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    spool = received(client, token)
    job(db, spool, at("2026-03-10"), ams_g=40, result=PrintJobResult.FAILED)
    job(db, spool, None, ams_g=None, estimate_g=200)

    assert stats(viewer)["grams_used"] == {"grams": 40, "provisional": True}


def test_jobs_outside_the_range_are_left_out(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    spool = received(client, token)
    job(db, spool, at("2025-12-31"), ams_g=300)
    job(db, spool, at("2026-07-01"), ams_g=300)

    assert stats(viewer)["grams_used"] == {"grams": 0, "provisional": False}


# --- Reconciliation (ADR-0029) ------------------------------------------------------------------


def test_a_spool_known_full_reconciles_to_its_net_weight_when_it_empties(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    spool = received(client, token, weight=1000)
    job(db, spool, at("2026-03-10"), ams_g=300)
    job(db, spool, at("2026-04-05"), ams_g=500)

    empty(client, spool, "2026-04-20")

    found = stats(viewer)
    # 800 g measured, 1000 g held: each job scaled by 1000 / 800.
    assert used(found)["2026-03-01"] == (375, False)
    assert used(found)["2026-04-01"] == (625, False)
    assert found["grams_used"] == {"grams": 1000, "provisional": False}
    assert emptied(found) == {
        "2026-01-01": 0,
        "2026-02-01": 0,
        "2026-03-01": 0,
        "2026-04-01": 1,
        "2026-05-01": 0,
        "2026-06-01": 0,
    }
    assert found["spools_emptied"] == 1


def test_a_spool_opened_by_a_scan_first_is_known_full(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    tag = SyntheticTag(spool_weight_g=750)
    spool = scan(client, token, tag, "opened", scanned_at=at("2026-02-01"))["spool"]["id"]
    job(db, spool, at("2026-03-10"), ams_g=500)

    empty(client, spool, "2026-03-20")

    assert stats(viewer)["grams_used"] == {"grams": 750, "provisional": False}


def test_a_spool_the_ams_saw_first_reconciles_to_its_first_remaining_pct(
    client: TestClient, viewer: TestClient, db: Session
) -> None:
    # The AMS gave it the fallback net weight, 1000 g.
    spool = seen_by_ams(db, 80)
    job(db, spool, at("2026-04-05"), ams_g=300, start_pct=60)
    job(db, spool, at("2026-03-10"), ams_g=200, start_pct=80)

    empty(client, spool, "2026-04-20")

    found = stats(viewer)
    # The earliest job started at 80 %: 800 g held, over 500 g measured.
    assert used(found)["2026-03-01"] == (320, False)
    assert used(found)["2026-04-01"] == (480, False)


def test_a_spool_the_ams_saw_first_is_known_full_once_received_before_it(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    """Accept as new records a Received just before the AMS's Opened."""
    spool = seen_by_ams(db, 80, day="2026-02-01")
    response = client.post(
        f"/api/v1/spools/{spool}/events",
        json={"action": "received", "occurred_at": at("2026-01-31").isoformat()},
        headers=admin(),
    )
    assert response.status_code == 200, response.text
    job(db, spool, at("2026-03-10"), ams_g=200, start_pct=80)

    empty(client, spool, "2026-04-20")

    assert stats(viewer)["grams_used"] == {"grams": 1000, "provisional": False}


def test_a_spool_accepted_as_new_reconciles_to_its_net_weight(
    client: TestClient, viewer: TestClient, editor: TestClient, db: Session
) -> None:
    """Accept as new in Review makes it known full; undoing its Received goes back to the
    AMS's first remaining %."""
    spool = seen_by_ams(db, 80, day="2026-02-01")
    [opened] = editor.get("/api/v1/review").json()["flagged_events"]
    response = editor.post(
        f"/api/v1/review/events/{opened['id']}/accept-as-new", json={}, headers=CSRF
    )
    assert response.status_code == 200, response.text
    job(db, spool, at("2026-03-10"), ams_g=200, start_pct=80)

    empty(client, spool, "2026-04-20")

    assert stats(viewer)["grams_used"] == {"grams": 1000, "provisional": False}
    client.post(f"/api/v1/events/{response.json()['id']}/revert", headers=admin())
    assert stats(viewer)["grams_used"] == {"grams": 800, "provisional": False}


def test_a_spool_with_nothing_to_reconcile_to_keeps_its_jobs_figures(
    client: TestClient, viewer: TestClient, db: Session
) -> None:
    """The AMS saw it first without a remaining %, so nobody knows what it held."""
    spool = seen_by_ams(db, None)
    job(db, spool, at("2026-03-10"), estimate_g=120)
    job(db, spool, at("2026-04-05"), estimate_g=80)

    empty(client, spool, "2026-04-20")

    found = stats(viewer)
    assert used(found)["2026-03-01"] == (120, False)
    assert used(found)["2026-04-01"] == (80, False)
    assert found["spools_emptied"] == 1


def test_hand_corrections_stay_fixed_and_the_other_jobs_share_the_difference(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool = received(client, token, weight=1000)
    job(db, spool, at("2026-02-10"), ams_g=100)
    job(db, spool, at("2026-03-10"), ams_g=300)
    weighed = job(db, spool, at("2026-04-05"), ams_g=250)
    correct(editor, weighed, spool, 400)

    empty(client, spool, "2026-04-20")

    found = used(stats(editor))
    # 600 g left for the other two, shared 100 : 300.
    assert found["2026-02-01"] == (150, False)
    assert found["2026-03-01"] == (450, False)
    assert found["2026-04-01"] == (400, False)


def test_hand_corrections_that_reach_the_total_leave_the_other_jobs_none(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool = received(client, token, weight=1000)
    job(db, spool, at("2026-02-10"), ams_g=100)
    weighed = job(db, spool, at("2026-04-05"), ams_g=250)
    correct(editor, weighed, spool, 1100)

    empty(client, spool, "2026-04-20")

    found = stats(editor)
    assert used(found)["2026-02-01"] == NOTHING
    # A weighed figure is kept as typed, even over the net weight.
    assert used(found)["2026-04-01"] == (1100, False)


def test_when_the_other_jobs_used_nothing_the_difference_is_unassigned_on_the_empty_day(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool = received(client, token, weight=1000)
    # The AMS ended higher than it started: 0 g.
    job(db, spool, at("2026-02-10"), ams_g=-20)
    weighed = job(db, spool, at("2026-03-10"), ams_g=250)
    correct(editor, weighed, spool, 400)

    empty(client, spool, "2026-05-03")

    found = used(stats(editor))
    assert found["2026-02-01"] == NOTHING
    assert found["2026-03-01"] == (400, False)
    assert found["2026-05-01"] == (600, False)


def test_a_spool_that_empties_with_no_jobs_counts_what_it_held_on_the_empty_day(
    client: TestClient, token: str, viewer: TestClient
) -> None:
    spool = received(client, token, weight=750)

    empty(client, spool, "2026-05-03")

    found = stats(viewer)
    assert used(found)["2026-05-01"] == (750, False)
    assert found["grams_used"] == {"grams": 750, "provisional": False}


def test_undoing_an_empty_undoes_its_reconciliation(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    spool = received(client, token, weight=1000)
    job(db, spool, at("2026-03-10"), ams_g=300)
    job(db, spool, at("2026-04-05"), ams_g=500)
    event_id = empty(client, spool, "2026-04-20")
    assert stats(viewer)["grams_used"]["grams"] == 1000

    response = client.post(f"/api/v1/events/{event_id}/revert", headers=admin())
    assert response.status_code == 200, response.text

    found = stats(viewer)
    assert used(found)["2026-03-01"] == (300, True)
    assert used(found)["2026-04-01"] == (500, True)
    assert found["spools_emptied"] == 0


def test_a_period_is_provisional_when_any_of_it_is_from_a_spool_still_open(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    done = received(client, token, weight=1000)
    job(db, done, at("2026-03-10"), ams_g=1000)
    empty(client, done, "2026-03-20")
    still_open = received(client, token)
    job(db, still_open, at("2026-03-12"), ams_g=50)

    found = stats(viewer)
    assert used(found)["2026-03-01"] == (1050, True)


# --- Periods in TZ ------------------------------------------------------------------------------


def test_periods_follow_the_time_zone(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    response = client.put(
        "/api/v1/settings/general", json={"values": {"tz": "America/New_York"}}, headers=admin()
    )
    assert response.status_code == 200, response.text
    spool = received(client, token)
    # Saturday 28 February, 22:00 in New York.
    job(db, spool, datetime(2026, 3, 1, 3, tzinfo=UTC), ams_g=10)
    # Sunday 1 March, 22:00 in New York.
    job(db, spool, datetime(2026, 3, 2, 3, tzinfo=UTC), ams_g=20)

    days = stats(viewer, {"from": "2026-02-27", "to": "2026-03-02", "group": "day"})
    weeks = stats(viewer, {"from": "2026-02-16", "to": "2026-03-08", "group": "week"})
    months = stats(viewer, {"from": "2026-02-01", "to": "2026-03-31", "group": "month"})

    assert used(days) == {
        "2026-02-27": NOTHING,
        "2026-02-28": (10, True),
        "2026-03-01": (20, True),
        "2026-03-02": NOTHING,
    }
    # Weeks start on Monday.
    assert used(weeks) == {
        "2026-02-16": NOTHING,
        "2026-02-23": (30, True),
        "2026-03-02": NOTHING,
    }
    assert used(months) == {"2026-02-01": (10, True), "2026-03-01": (20, True)}


def test_a_period_partly_in_the_range_counts_only_that_part(
    client: TestClient, token: str, viewer: TestClient, db: Session
) -> None:
    spool = received(client, token)
    job(db, spool, at("2026-03-02"), ams_g=10)
    job(db, spool, at("2026-03-20"), ams_g=20)

    found = stats(viewer, {"from": "2026-03-10", "to": "2026-03-31", "group": "month"})

    assert used(found) == {"2026-03-01": (20, True)}


def test_the_range_defaults_to_the_last_12_months_by_month(
    client: TestClient, viewer: TestClient
) -> None:
    found = stats(viewer, {})

    today = datetime.now(ZoneInfo("UTC")).date()
    assert found["to"] == today.isoformat()
    assert found["group"] == "month"
    starts = [p["start"] for p in found["periods"]]
    assert len(starts) == 12
    assert starts[-1] == today.replace(day=1).isoformat()
    assert found["from"] == starts[0]
    assert date.fromisoformat(starts[0]).day == 1


# --- Validation and access ----------------------------------------------------------------------


@pytest.mark.parametrize(
    "params",
    [
        {"from": "2026-03-01", "to": "2026-02-28"},
        {"from": "2026-02-30", "to": "2026-03-01"},
        {"from": "2010-01-01", "to": "2026-03-01"},
        {"from": "2026-01-01", "to": "2026-03-01", "group": "year"},
    ],
)
def test_bad_or_reversed_ranges_are_refused(viewer: TestClient, params: dict[str, str]) -> None:
    response = viewer.get(STATS, params=params)

    assert response.status_code == 422
    [problem] = response.json()["detail"]
    assert problem["loc"][0] == "query"


@pytest.mark.parametrize("role", list(Role))
def test_every_role_can_read_stats(app: FastAPI, client: TestClient, role: Role) -> None:
    user = signed_in(app, role, username=f"{role.value}-reader")

    assert user.get(STATS).status_code == 200


@pytest.mark.parametrize("role", list(Role))
def test_every_machine_token_can_read_stats(client: TestClient, role: Role) -> None:
    made = client.post(
        "/api/v1/tokens", json={"name": "Script", "role": role.value}, headers=admin()
    )
    assert made.status_code == 201, made.text

    assert client.get(STATS, headers=bearer(made.json()["token"])).status_code == 200


def test_stats_need_a_sign_in(client: TestClient) -> None:
    assert client.get(STATS).status_code == 401
