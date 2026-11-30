"""The shopping list history: what people did to each product's item, with who and when and
the item's on order once it was done. Entries are only ever added, never edited."""

from collections import defaultdict
from dataclasses import dataclass
from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session, selectinload

from rollcall.db.models import MachineToken, User
from rollcall.db.shopping_models import ShoppingHistory
from rollcall.domain.enums import ShoppingAction
from rollcall.services.made_by import made_by
from rollcall.services.shopping_list.items import find_item

# How many entries an item's expanded view shows.
RECENT = 5


@dataclass(frozen=True)
class ShoppingHistoryEntry:
    action: ShoppingAction
    # The spools or the size in grams the action concerned, if any.
    spools: int | None
    size_g: int | None
    # The item's on order once it was done.
    on_order: int
    # Who did it: a person, a machine token, or "a token" (made_by).
    by: str
    at: datetime


def by(user: User | None, token: MachineToken | None) -> str:
    """Who did something, as the shopping list shows it (made_by)."""
    return made_by(user, token)


def on_order(session: Session, product_id: int) -> int:
    item = find_item(session, product_id)
    return item.on_order if item else 0


def record(
    session: Session,
    product_id: int,
    action: ShoppingAction,
    user_id: int | None,
    now: datetime,
    *,
    spools: int | None = None,
    size_g: int | None = None,
    machine_token_id: int | None = None,
) -> None:
    session.add(
        ShoppingHistory(
            product_id=product_id,
            action=action,
            spools=spools,
            size_g=size_g,
            on_order=on_order(session, product_id),
            user_id=user_id,
            machine_token_id=machine_token_id,
            at=now,
        )
    )
    session.flush()


def recent(session: Session) -> dict[int, list[ShoppingHistoryEntry]]:
    """Each product's most recent entries, newest first."""
    found: dict[int, list[ShoppingHistoryEntry]] = defaultdict(list)
    query = (
        select(ShoppingHistory)
        .options(selectinload(ShoppingHistory.user), selectinload(ShoppingHistory.machine_token))
        .order_by(ShoppingHistory.at.desc(), ShoppingHistory.id.desc())
    )
    for entry in session.scalars(query):
        kept = found[entry.product_id]
        if len(kept) < RECENT:
            kept.append(
                ShoppingHistoryEntry(
                    entry.action,
                    entry.spools,
                    entry.size_g,
                    entry.on_order,
                    by(entry.user, entry.machine_token),
                    entry.at,
                )
            )
    return found
