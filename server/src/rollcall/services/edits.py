"""Changes made by people in the web app: manual actions and entry, spool and product
edits, and resolving Review items. Callers own the transaction; nothing here commits.
"""

from collections.abc import Sequence
from datetime import datetime, timedelta

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Event, Product, Spool, Tag
from rollcall.domain.enums import EventSource, EventType, SpoolState
from rollcall.domain.state import replay
from rollcall.services import grams
from rollcall.services.events import AppendResult, append_event, to_record

# How long before the AMS's Opened Accept as new dates its Received.
ACCEPTED_AS_NEW_BEFORE = timedelta(seconds=1)


class EditError(ValueError):
    """The change conflicts with the current data (HTTP 409)."""


class NotFound(LookupError):
    """Something the change refers to does not exist (HTTP 404)."""


def record_action(
    session: Session,
    spool: Spool,
    action: EventType,
    occurred_at: datetime,
    *,
    user_id: int | None,
    machine_token_id: int | None = None,
) -> AppendResult:
    """A manual received, opened or empty, by a person or, with the source Machine token, by
    a machine token. The state rules are the scanner's, except that reopening an empty spool
    by hand is a correction and not flagged."""
    return append_event(
        session,
        spool,
        action,
        hand_source(machine_token_id),
        occurred_at,
        user_id=user_id,
        machine_token_id=machine_token_id,
    )


def hand_source(machine_token_id: int | None) -> EventSource:
    """The source of an event recorded by hand: Machine token when a token made it."""
    return EventSource.UI if machine_token_id is None else EventSource.MACHINE_TOKEN


def add_placeholder(
    session: Session,
    product: Product,
    received_at: datetime,
    *,
    user_id: int | None,
    machine_token_id: int | None = None,
    location: str | None = None,
    notes: str | None = None,
) -> Spool:
    """Manual entry: a spool with no tray UID yet, recorded as received. The first scan
    of this product's tag links to the oldest such placeholder."""
    spool = Spool(product=product, location=location, notes=notes)
    session.add(spool)
    grams.give_fallback_net_weight(session, spool)
    session.flush()
    record_action(
        session,
        spool,
        EventType.RECEIVED,
        received_at,
        user_id=user_id,
        machine_token_id=machine_token_id,
    )
    return spool


def set_location(session: Session, spool_ids: Sequence[int], location: str | None) -> list[Spool]:
    """Move several spools at once. All must exist, or nothing changes."""
    wanted = set(spool_ids)
    spools = list(session.scalars(select(Spool).where(Spool.id.in_(wanted)).order_by(Spool.id)))
    missing = wanted - {s.id for s in spools}
    if missing:
        raise NotFound(f"no such spool: {', '.join(str(i) for i in sorted(missing))}")
    for spool in spools:
        spool.location = location
    return spools


def accept_event(
    event: Event, now: datetime, *, user_id: int | None, machine_token_id: int | None = None
) -> None:
    """Review: the flagged event was right. Accepting twice changes nothing."""
    if not event.flagged:
        raise EditError("only flagged events can be accepted")
    if event.reverted_by is not None:
        raise EditError("the event has been undone")
    if event.reviewed_at is None:
        event.reviewed_at = now
        event.reviewed_by = user_id
        event.reviewed_by_token_id = machine_token_id


def can_accept_as_new(event: Event) -> bool:
    """Whether the event is a flagged AMS Opened on a spool the AMS saw first: still in
    effect, and the spool's first action (received and opened in one step)."""
    if not (
        event.flagged
        and event.type is EventType.OPENED
        and event.source is EventSource.AMS
        and event.reverted_by is None
    ):
        return False
    step = replay(to_record(e) for e in event.spool.events).steps.get(event.id)
    return step is not None and step.implicit_receive


def accept_as_new(
    session: Session,
    event: Event,
    now: datetime,
    *,
    user_id: int | None,
    machine_token_id: int | None = None,
    spool_price_minor: int | None = None,
) -> Event:
    """Review, Accept as new: the spool the AMS saw first went in full. Record a Received
    just before the AMS's Opened, so the spool counts as known full, and accept the flag.
    Grams left keeps the AMS's figure, if it gave one. Returns the Received, whose undo
    leaves the spool as plain Accept would."""
    if not can_accept_as_new(event):
        raise EditError("only an AMS Opened on a spool the AMS saw first can be accepted as new")
    spool = event.spool
    received = record_action(
        session,
        spool,
        EventType.RECEIVED,
        event.occurred_at - ACCEPTED_AS_NEW_BEFORE,
        user_id=user_id,
        machine_token_id=machine_token_id,
    ).event
    grams.from_remaining_pct(spool)
    accept_event(event, now, user_id=user_id, machine_token_id=machine_token_id)
    if spool_price_minor is not None:
        spool.spool_price_minor = spool_price_minor
    return received


def unaccept_event(event: Event) -> None:
    """Review, Bring back: return an accepted flagged event to Review. Doing it twice
    changes nothing."""
    if not event.flagged:
        raise EditError("only flagged events can be brought back")
    if event.reverted_by is not None:
        raise EditError("the event has been undone")
    event.reviewed_at = None
    event.reviewed_by = None
    event.reviewed_by_token_id = None


def _unidentified(session: Session, uid: str) -> Tag:
    tag = session.scalar(select(Tag).where(Tag.uid == uid.strip().upper()))
    if tag is None:
        raise NotFound("no such tag")
    if tag.spool_id is not None:
        raise EditError("the tag belongs to a spool, so it is not unidentified")
    return tag


def restore_tag(session: Session, uid: str) -> Tag:
    """Review, Bring back: show a dismissed unidentified tag again."""
    tag = _unidentified(session, uid)
    tag.dismissed_at = None
    return tag


def dismiss_tag(session: Session, uid: str, now: datetime) -> Tag:
    """Review: hide an unidentified tag. Dismissing twice changes nothing."""
    tag = _unidentified(session, uid)
    if tag.dismissed_at is None:
        tag.dismissed_at = now
    return tag


def _likely_empty_spool(session: Session, spool_id: int) -> Spool:
    spool = session.get(Spool, spool_id)
    if spool is None:
        raise NotFound("no such spool")
    return spool


def dismiss_likely_empty(session: Session, spool_id: int, now: datetime) -> Spool:
    """Review: hide a spool's "Likely empty" suggestion. A report above 0% clears this."""
    spool = _likely_empty_spool(session, spool_id)
    if spool.likely_empty_dismissed_at is not None:
        return spool
    if spool.state is not SpoolState.OPEN or spool.remaining_pct != 0:
        raise EditError("the spool is not likely empty")
    spool.likely_empty_dismissed_at = now
    return spool


def restore_likely_empty(session: Session, spool_id: int) -> Spool:
    """Review, Bring back: show a dismissed "Likely empty" suggestion again."""
    spool = _likely_empty_spool(session, spool_id)
    if spool.likely_empty_dismissed_at is None:
        raise EditError("the suggestion was not dismissed")
    spool.likely_empty_dismissed_at = None
    return spool
