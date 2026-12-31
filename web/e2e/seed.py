"""Fill the end-to-end test database, which the front door has made, with one user per role and a
little stock.

The stock is written as plain rows: the Rust front door has the rules that would make them.

Run with the server's environment: uv run --project ../server python e2e/seed.py <db-url>
"""

import sys
from datetime import UTC, datetime, timedelta

from sqlalchemy.orm import Session

from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.models import Event, Printer, PrinterSlot, Product, Spool
from rollcall.domain.enums import EventSource, EventType, Role, SpoolState
from rollcall.services.accounts import create_user

PASSWORD = "e2e password 123"  # noqa: S105 - test value for a throwaway database


def add_stock(session: Session) -> None:
    """Black PLA: spool 1 sealed, spool 2 open at 12% (low stock, nearly out).
    Gray PETG: spool 3 sealed. Spool 1 also has a second Received flagged for Review."""
    start = datetime.now(UTC) - timedelta(days=10)
    black = Product(
        material_id="GFA00",
        variant_id="A00-K00",
        filament_type="PLA",
        color_rgba="000000FF",
        display_name="Black PLA Basic",
        low_stock_threshold=1,
    )
    petg = Product(
        filament_type="PETG",
        color_rgba="515151FF",
        display_name="Dark Gray PETG HF",
        provisional=True,
    )
    sealed = add_spool(session, black, start, location="Shelf A")
    add_event(session, sealed, EventType.RECEIVED, start + timedelta(days=2), flagged=True)
    opened = add_spool(session, black, start, location="AMS slot 1")
    open_spool(session, opened, start + timedelta(days=1))
    opened.remaining_pct = 12
    add_spool(session, petg, start, location="Shelf B")
    add_printer(session, opened, add_likely_empty(session, start))


def add_spool(
    session: Session, product: Product, received_at: datetime, location: str | None = None
) -> Spool:
    """A full, sealed spool."""
    spool = Spool(
        product=product,
        state=SpoolState.SEALED,
        received_at=received_at,
        net_weight_g=1000,
        grams_left_g=1000,
        location=location,
        arrival_counted=True,
    )
    session.add(spool)
    session.flush()  # Spools are numbered in the order they are added.
    add_event(session, spool, EventType.RECEIVED, received_at)
    return spool


def open_spool(session: Session, spool: Spool, opened_at: datetime) -> None:
    spool.state = SpoolState.OPEN
    spool.opened_at = opened_at
    add_event(session, spool, EventType.OPENED, opened_at)


def add_event(
    session: Session, spool: Spool, action: EventType, when: datetime, *, flagged: bool = False
) -> None:
    session.add(
        Event(
            spool=spool,
            type=action,
            source=EventSource.UI,
            occurred_at=when,
            flagged=flagged,
            payload_json=None,  # Stored as JSON's null, as the server does.
        )
    )
    session.flush()


def add_likely_empty(session: Session, start: datetime) -> Spool:
    """White PLA: spool 4 open at 0%, so Review suggests marking it empty."""
    white = Product(
        material_id="GFA00",
        variant_id="A00-W01",
        filament_type="PLA",
        color_rgba="FFFFFFFF",
        display_name="White PLA Basic",
    )
    spool = add_spool(session, white, start)
    open_spool(session, spool, start + timedelta(days=3))
    spool.remaining_pct = 0
    return spool


def add_printer(session: Session, *loaded: Spool) -> None:
    """A printer that is not in PRINTERS (so not connected): its AMS has spool 2 in slot 1,
    spool 4 in slot 2, a filament without a Bambu tag in slot 3 and nothing in slot 4."""
    now = datetime.now(UTC)
    printer = Printer(name="E2E P1S", serial="E2E0001", host="192.0.2.10", port=8883)
    printer.slots = [
        PrinterSlot(
            ams_index=0,
            tray_index=i,
            spool=spool,
            filament_type="PLA",
            color_rgba=spool.product.color_rgba,
            remaining_pct=spool.remaining_pct,
            updated_at=now,
        )
        for i, spool in enumerate(loaded)
    ]
    printer.slots += [
        PrinterSlot(
            ams_index=0, tray_index=2, filament_type="PETG", color_rgba="FF0000FF", updated_at=now
        ),
        PrinterSlot(ams_index=0, tray_index=3, updated_at=now),
    ]
    session.add(printer)


def main(url: str) -> None:
    engine = create_db_engine(url)
    with create_session_factory(engine)() as session:
        for role in Role:
            create_user(session, f"e2e-{role.value}", PASSWORD, role)
        add_stock(session)
        session.commit()
    engine.dispose()


if __name__ == "__main__":
    main(sys.argv[1])
