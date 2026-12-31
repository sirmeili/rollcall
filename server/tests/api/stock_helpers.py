"""Stock on the shelf of a running app. Scans and changes by hand are in the Rust front door
(`server-rs/`), which these tests run without, so the helpers make them in the database, each in
a transaction of its own that sets off what a change to the stock does."""

import secrets
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass, field
from datetime import datetime
from typing import Any
from uuid import UUID

import shopping_by_hand
import stock_by_hand
from catalog_rows import BLACK_TAG
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.auth import hash_token
from rollcall.db.catalog_models import CatalogVariant
from rollcall.db.models import Device, Event, Product, Spool
from rollcall.db.types import utcnow
from rollcall.domain.enums import EventSource, EventType
from rollcall.services import stock_changes
from rollcall.services.catalog_links import set_manual
from rollcall.services.events import append_event
from rollcall.services.naming import default_name


@dataclass(frozen=True)
class Roll:
    """A roll of filament with a tag. The default is a new roll of black PLA Basic."""

    tray_uid: str = field(default_factory=lambda: secrets.token_hex(16).upper())
    material_id: str = "GFA00"
    variant_id: str = "A00-K00"
    filament_type: str = "PLA"
    detailed_filament_type: str = "PLA Basic"
    color_rgba: str = "000000FF"
    spool_weight_g: int = 1000


@contextmanager
def saved(client: TestClient) -> Iterator[Session]:
    """A session of the app's own, committed at the end."""
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        yield session
        session.commit()


def scan(
    client: TestClient,
    token: str,
    roll: Roll,
    action: str,
    *,
    scanned_at: datetime | None = None,
) -> dict[str, Any]:
    """The scanner with this token records `action` on the roll. Gives the IDs that the scan's
    answer has, and the product's name."""
    with saved(client) as session:
        device = session.scalars(select(Device).where(Device.token_hash == hash_token(token))).one()
        product = _product(session, roll)
        spool = session.scalar(select(Spool).where(Spool.tray_uid == roll.tray_uid))
        if spool is None:
            spool = Spool(tray_uid=roll.tray_uid, product=product, net_weight_g=roll.spool_weight_g)
            session.add(spool)
        event = append_event(
            session,
            spool,
            EventType(action),
            EventSource.SCANNER,
            scanned_at or utcnow(),
            device_id=device.id,
        ).event
        session.flush()
        return {
            "event_id": str(event.id),
            "product": {"id": product.id, "display_name": product.display_name},
            "spool": {"id": spool.id},
        }


def _product(session: Session, roll: Roll) -> Product:
    """The roll's product. A new one with Black's tag IDs is linked to Black and has its catalog
    name, once the catalog has it."""
    ids = {
        "material_id": roll.material_id,
        "variant_id": roll.variant_id,
        "color_rgba": roll.color_rgba,
    }
    product = session.scalar(select(Product).filter_by(**ids))
    if product is None:
        name = default_name(roll.detailed_filament_type, roll.color_rgba)
        product = Product(**ids, filament_type=roll.filament_type, display_name=name)
        if (roll.material_id, roll.variant_id) == BLACK_TAG:
            black = session.get(CatalogVariant, "var-black")
            if black is not None:
                product.catalog_auto_uuid, product.display_name = black.uuid, "Black PLA Basic"
        session.add(product)
        session.flush()
    return product


def add_product(
    client: TestClient, name: str, color_rgba: str, filament_type: str = "PLA", **values: Any
) -> int:
    """A product added by hand, which no tag has filled in. Its ID."""
    with saved(client) as session:
        product = Product(
            display_name=name,
            color_rgba=color_rgba,
            filament_type=filament_type,
            provisional=True,
            **values,
        )
        session.add(product)
        session.flush()
        return product.id


def change_product(client: TestClient, product_id: int, **values: Any) -> None:
    with saved(client) as session:
        product = session.get_one(Product, product_id)
        for name, value in values.items():
            setattr(product, name, value)


def link(
    client: TestClient,
    product_id: int,
    color: str | None,
    *,
    user_id: int | None = None,
    machine_token_id: int | None = None,
) -> None:
    """Link the product to a catalog color by hand, or clear that link."""
    with saved(client) as session:
        product = session.get_one(Product, product_id)
        set_manual(session, product, color, user_id, utcnow(), machine_token_id=machine_token_id)


def set_on_order(client: TestClient, product_id: int, spools: int) -> None:
    """An Editor's change of the spools on order."""
    with saved(client) as session:
        shopping_by_hand.set_on_order(session, product_id, spools)


def add_spool(client: TestClient, product_id: int) -> int:
    """A spool of the product added by hand. Its ID."""
    with saved(client) as session:
        product = session.get_one(Product, product_id)
        return stock_by_hand.add_spool(session, product, utcnow()).id


def act(client: TestClient, spool_id: int, action: str, when: datetime | None = None) -> None:
    """Record received, opened or empty by hand."""
    with saved(client) as session:
        spool = session.get_one(Spool, spool_id)
        append_event(session, spool, EventType(action), EventSource.UI, when or utcnow())


def set_grams_left(
    client: TestClient, spool_id: int, grams_left_g: int, net_weight_g: int = 1000
) -> None:
    """An Admin's edit of the spool's grams."""
    with saved(client) as session:
        spool = session.get_one(Spool, spool_id)
        spool.net_weight_g, spool.grams_left_g = net_weight_g, grams_left_g
        stock_changes.changed(session)


def undo(client: TestClient, event_id: str) -> None:
    with saved(client) as session:
        stock_by_hand.undo(session, session.get_one(Event, UUID(event_id)), utcnow())
