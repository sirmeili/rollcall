"""Grams used, reconciled (ADR-0029), as the filament cost of print requests and collections
reads them. The stats work them out in the Rust front door, with the same cases in
`server-rs/tests/stats.rs`."""

from datetime import UTC, datetime, timedelta
from uuid import uuid4

import pytest
from sqlalchemy.orm import Session

from rollcall.db.models import Event, Product, Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import EventSource, EventType, SpoolState
from rollcall.services.grams_used import reconcile

RECEIVED = (EventType.RECEIVED, EventSource.SCANNER)
OPENED_BY_SCAN = (EventType.OPENED, EventSource.SCANNER)
OPENED_BY_HAND = (EventType.OPENED, EventSource.UI)
OPENED_BY_AMS = (EventType.OPENED, EventSource.AMS)


def at(day: int) -> datetime:
    return datetime(2026, 3, day, 12, tzinfo=UTC)


def spool(
    session: Session,
    *events: tuple[EventType, EventSource],
    emptied: bool = True,
    net_weight_g: int | None = 1000,
) -> Spool:
    """A spool with these events, a day apart from 1 March, emptied on the 30th."""
    product = Product(filament_type="PLA", color_rgba="000000FF", display_name="Black")
    made = Spool(
        product=product,
        state=SpoolState.EMPTY if emptied else SpoolState.OPEN,
        emptied_at=at(30) if emptied else None,
        net_weight_g=net_weight_g,
    )
    for day, (kind, source) in enumerate(events, start=1):
        made.events.append(
            Event(id=uuid4(), type=kind, source=source, occurred_at=at(day), recorded_at=at(day))
        )
    session.add(made)
    session.flush()
    return made


def job(
    session: Session,
    used: Spool,
    day: int,
    *,
    ams_g: int | None = None,
    estimate_g: int | None = None,
    admin_g: int | None = None,
    start_pct: int | None = None,
    running: bool = False,
) -> None:
    printed = PrintJob(
        printer_name="P1S",
        task_id=f"task-{day}",
        started_at=at(day) - timedelta(hours=1),
        ended_at=None if running else at(day),
    )
    printed.slots.append(
        PrintJobSlot(
            ams_index=0,
            tray_index=0,
            spool_id=used.id,
            start_pct=start_pct,
            ams_g=ams_g,
            estimate_g=estimate_g,
            admin_g=admin_g,
        )
    )
    session.add(printed)
    session.flush()


def grams(session: Session, used: Spool) -> list[tuple[float, bool]]:
    """Each ended job's grams on the spool and whether they are provisional, oldest first."""
    return [(use.grams, use.provisional) for use in reconcile(session, [used.id])]


def test_no_spools_used_nothing(session: Session) -> None:
    assert reconcile(session, []) == []


def test_a_spool_still_open_keeps_its_ended_jobs_figures_as_provisional(session: Session) -> None:
    open_spool = spool(session, RECEIVED, emptied=False)
    job(session, open_spool, 10, ams_g=300)
    job(session, open_spool, 11, estimate_g=500)
    job(session, open_spool, 12, estimate_g=200, running=True)

    assert grams(session, open_spool) == [(300, True), (500, True)]


@pytest.mark.parametrize(
    "events",
    [
        [RECEIVED],
        [OPENED_BY_SCAN],
        [OPENED_BY_HAND],
        # Accept as new records a Received before the AMS's Opened.
        [RECEIVED, OPENED_BY_AMS],
    ],
)
def test_a_spool_known_full_reconciles_to_its_net_weight(
    session: Session, events: list[tuple[EventType, EventSource]]
) -> None:
    full = spool(session, *events)
    job(session, full, 10, ams_g=300, start_pct=80)
    job(session, full, 11, ams_g=500)

    # 800 g measured, 1000 g held: each job scaled by 1000 / 800.
    assert grams(session, full) == [(375, False), (625, False)]


def test_a_spool_the_ams_saw_first_reconciles_to_its_first_remaining_pct(
    session: Session,
) -> None:
    seen = spool(session, OPENED_BY_AMS)
    job(session, seen, 11, ams_g=300, start_pct=60)
    job(session, seen, 10, ams_g=200, start_pct=80)

    # The earliest job started at 80 %: 800 g held, over 500 g measured.
    assert grams(session, seen) == [(320, False), (480, False)]


def test_an_undone_event_does_not_make_a_spool_full(session: Session) -> None:
    seen = spool(session, RECEIVED, OPENED_BY_AMS)
    seen.events[0].reverted_by = seen.events[1].id
    job(session, seen, 10, ams_g=200, start_pct=80)

    assert grams(session, seen) == [(800, False)]


@pytest.mark.parametrize(
    ("events", "net_weight_g"), [([OPENED_BY_AMS], 1000), ([], 1000), ([RECEIVED], None)]
)
def test_with_nothing_to_say_what_it_held_the_figures_stand(
    session: Session, events: list[tuple[EventType, EventSource]], net_weight_g: int | None
) -> None:
    unknown = spool(session, *events, net_weight_g=net_weight_g)
    job(session, unknown, 10, estimate_g=120)
    job(session, unknown, 11, estimate_g=80)

    assert grams(session, unknown) == [(120, False), (80, False)]


@pytest.mark.parametrize(
    ("weighed", "expected"),
    [
        # 600 g left for the other two, shared 100 : 300.
        (400, [(150, False), (450, False), (400, False)]),
        # A weighed figure is kept as typed, even over the net weight.
        (1100, [(0, False), (0, False), (1100, False)]),
    ],
)
def test_hand_corrections_stay_fixed_and_the_other_jobs_share_the_difference(
    session: Session, weighed: int, expected: list[tuple[float, bool]]
) -> None:
    full = spool(session, RECEIVED)
    job(session, full, 10, ams_g=100)
    job(session, full, 11, ams_g=300)
    job(session, full, 12, ams_g=250, admin_g=weighed)

    assert grams(session, full) == expected


def test_other_jobs_that_used_nothing_stay_at_nothing(session: Session) -> None:
    full = spool(session, RECEIVED)
    # The AMS ended higher than it started: 0 g.
    job(session, full, 10, ams_g=-20)
    job(session, full, 11, ams_g=250, admin_g=400)

    assert grams(session, full) == [(0, False), (400, False)]
