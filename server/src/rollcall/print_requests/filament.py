"""A request's filament: grams and holds on its filament choices.

Each choice is a holder in Inventory's hold service, as `filament_choice` and its ID. A
product choice is held on that product; a catalog color choice on the product whose
effective catalog link is that color, and with none, all its grams are short. A choice is
covered when it is short 0 g: see `short` for how an over-held spool is shared.

**Approve** takes grams for every choice, from 1 to 100,000, for the whole quantity. In one
transaction it records Approved by the Admin, gives each catalog color choice with no linked
product the shopping list's "From the catalog" product, linked by hand by the Admin, places
holds, and moves on automatically, with no user: to Queued when every choice is covered,
otherwise to Waiting on Filament.

**Reprint** takes grams for every choice in the same way, pre-filled on the page from the
last attempt's. It places holds and lands on Queued when every choice is covered, otherwise
on Waiting on Filament: one move by the Admin either way, with no email.

The moves to Done, Failed and Cancelled release the request's holds, with that reason.

The retry when stock changes is in `filament_retry`, and holds changed by hand in
`holds_by_hand`.
"""

from collections import defaultdict
from datetime import datetime

from sqlalchemy import or_, select
from sqlalchemy.orm import Session

from rollcall.db.models import MachineToken, SpoolHold, User
from rollcall.db.request_models import (
    FilamentChoice,
    PrintRequest,
    RequestPrintJob,
    TakenShare,
)
from rollcall.domain.enums import ReleaseReason, RequestStatus
from rollcall.print_requests import pipeline
from rollcall.print_requests.pipeline import Moved, Mover
from rollcall.print_requests.read import sort_key
from rollcall.print_requests.refused import Refused
from rollcall.services import holds, shopping_list
from rollcall.services.catalog_links import UnknownColor, linked_product

HOLDER_TYPE = "filament_choice"

GRAMS_MIN = 1
GRAMS_MAX = 100_000
GRAMS = "grams"
_GRAMS_NEEDED = "Give the grams for this filament."
GRAMS_RANGE = f"Grams must be {GRAMS_MIN} to {GRAMS_MAX:,}."
_NOT_ITS_CHOICES = "Give grams only for its filaments."
_ONLY_ON_APPROVE = "Grams are given only when approving or reprinting."

# The moves that release a request's holds, and why.
_RELEASES = {
    RequestStatus.DONE: ReleaseReason.DONE,
    RequestStatus.FAILED: ReleaseReason.FAILED,
    RequestStatus.CANCELLED: ReleaseReason.CANCELLED,
}


def holder(choice: FilamentChoice) -> holds.Holder:
    return holds.Holder(HOLDER_TYPE, choice.id)


def product_id(session: Session, choice: FilamentChoice) -> int | None:
    """The product the choice is held on, if any."""
    if choice.product_id is not None:
        return choice.product_id
    product = linked_product(session, choice.catalog_uuid or "")
    return None if product is None else product.id


def _grams_problem(field: str) -> str:
    """The key a choice's grams problem is reported under: `grams.<choice ID>`."""
    return f"{GRAMS}.{field}"


def grams_in_range(grams: int) -> bool:
    """Whether a choice's or a hold's grams are from GRAMS_MIN to GRAMS_MAX."""
    return GRAMS_MIN <= grams <= GRAMS_MAX


# Approving and reprinting


def _checked(request: PrintRequest, grams: dict[int, int]) -> None:
    if set(grams) - {choice.id for choice in request.choices}:
        raise Refused.invalid({GRAMS: _NOT_ITS_CHOICES})
    found = {}
    for choice in request.choices:
        given = grams.get(choice.id)
        if given is None:
            found[_grams_problem(str(choice.id))] = _GRAMS_NEEDED
        elif not grams_in_range(given):
            found[_grams_problem(str(choice.id))] = GRAMS_RANGE
    if found:
        raise Refused.invalid(found)


def _give_products(
    session: Session,
    request: PrintRequest,
    user: User | None,
    now: datetime,
    token: MachineToken | None,
) -> None:
    """Give each catalog color choice with no linked product a "From the catalog" one, so
    its short lands on the shopping list. A color the catalog has dropped gets none."""
    for choice in request.choices:
        if choice.catalog_uuid is None:
            continue
        try:
            shopping_list.product_for_color(
                session,
                choice.catalog_uuid,
                user.id if user else None,
                now,
                machine_token_id=token.id if token else None,
            )
        except UnknownColor:
            continue


def _hold(session: Session, request: PrintRequest, grams: dict[int, int], now: datetime) -> bool:
    """Check the grams, give each choice its grams and hold them; whether every choice is
    covered."""
    _checked(request, grams)
    covered = True
    for choice in request.choices:
        choice.grams = grams[choice.id]
        placed = holds.place(
            session, holder(choice), product_id(session, choice), choice.grams, now
        )
        covered = covered and placed.short == 0
    return covered


def _approve(
    session: Session,
    request: PrintRequest,
    *,
    expected: RequestStatus,
    grams: dict[int, int],
    movers: set[Mover],
    user: User | None,
    note: str,
    now: datetime,
    token: MachineToken | None,
) -> Moved:
    """Approve with grams per choice ID, hold them and move on. Refused as `make_move` is,
    or refused INVALID per choice for missing or out-of-range grams."""
    approved = pipeline.make_move(
        request,
        expected=expected,
        to_status=RequestStatus.APPROVED,
        movers=movers,
        user=user,
        note=note,
        now=now,
        token=token,
    )
    _checked(request, grams)
    _give_products(session, request, user, now, token)
    covered = _hold(session, request, grams, now)
    landing = RequestStatus.QUEUED if covered else RequestStatus.WAITING_ON_FILAMENT
    pipeline.make_move(
        request,
        expected=RequestStatus.APPROVED,
        to_status=landing,
        movers={Mover.AUTOMATIC},
        user=None,
        note="",
        now=now,
    )
    return Moved(approved.request, approved.move, approved.user, approved.note, then=landing)


def _reprint(
    session: Session,
    request: PrintRequest,
    *,
    grams: dict[int, int],
    movers: set[Mover],
    user: User | None,
    note: str,
    now: datetime,
    token: MachineToken | None,
) -> Moved:
    """Reprint a Failed request with grams per choice ID, hold them, and land on Queued when
    covered or on Waiting on Filament when not. Refused as `_approve` is."""
    from_status, to_status = pipeline.REPRINT
    rule, cleaned = pipeline.check_move(
        request, expected=from_status, to_status=to_status, movers=movers, note=note
    )
    if not _hold(session, request, grams, now):
        rule = pipeline.landing(rule, RequestStatus.WAITING_ON_FILAMENT)
    # The new attempt starts with no print jobs, a job count of 1 and no mark.
    request.job_count = 1
    return pipeline.record(request, rule, user=user, note=cleaned, now=now, token=token)


def make_move(
    session: Session,
    request: PrintRequest,
    *,
    expected: RequestStatus,
    to_status: RequestStatus,
    grams: dict[int, int],
    movers: set[Mover],
    user: User | None,
    note: str,
    now: datetime,
    printer_name: str | None = None,
    token: MachineToken | None = None,
) -> Moved:
    """Move the request on as `pipeline.make_move` does, holding or releasing its filament
    as the move needs: Approve and Reprint hold `grams`, and Done, Failed and Cancelled
    release. `printer_name`: the printer whose print job makes an automatic move."""
    if to_status is RequestStatus.APPROVED:
        return _approve(
            session,
            request,
            expected=expected,
            grams=grams,
            movers=movers,
            user=user,
            note=note,
            now=now,
            token=token,
        )
    if (expected, to_status) == pipeline.REPRINT:
        return _reprint(
            session,
            request,
            grams=grams,
            movers=movers,
            user=user,
            note=note,
            now=now,
            token=token,
        )
    moved = pipeline.make_move(
        request,
        expected=expected,
        to_status=to_status,
        movers=movers,
        user=user,
        note=note,
        now=now,
        printer_name=printer_name,
        token=token,
    )
    if grams:
        raise Refused.invalid({GRAMS: _ONLY_ON_APPROVE})
    reason = _RELEASES.get(to_status)
    if reason is not None:
        for choice in request.choices:
            holds.release(session, holder(choice), reason, now)
    return moved


# Short and available grams


def _taken(session: Session, requests: list[PrintRequest]) -> dict[int, int]:
    """The grams the current attempts' finished print jobs took off each choice's holds, by
    choice ID: no longer wanted (#354)."""
    attempts = {request.id: pipeline.attempt(request) for request in requests}
    query = (
        select(SpoolHold.holder_id, RequestPrintJob.request_id, RequestPrintJob.attempt)
        .add_columns(TakenShare.grams)
        .join(TakenShare.hold)
        .join(TakenShare.link)
        .where(SpoolHold.holder_type == HOLDER_TYPE, RequestPrintJob.request_id.in_(attempts))
    )
    taken: dict[int, int] = defaultdict(int)
    for choice_id, request_id, attempt, grams in session.execute(query):
        if attempt == attempts[request_id]:
            taken[choice_id] += grams
    return taken


def short(session: Session, also: PrintRequest | None = None) -> dict[int, int]:
    """How short each choice with grams of a request that holds filament (and of `also`,
    in its place) is, by choice ID: its grams, less what the current attempt's finished
    print jobs took, less what it holds. An over-held spool's grams left go to the requests
    in Active-tab order, and a request's choices in the order they were added; a Printing
    request's holds take none of them."""
    holding = PrintRequest.status.in_(pipeline.HOLDING)
    where = holding if also is None else or_(holding, PrintRequest.id == also.id)
    requests = sorted(session.scalars(select(PrintRequest).where(where)), key=sort_key)
    taken = _taken(session, requests)
    targets: dict[holds.Holder, int] = {}
    for request in requests:
        for choice in sorted(request.choices, key=lambda c: c.id):
            if choice.grams is not None:
                targets[holder(choice)] = max(choice.grams - taken[choice.id], 0)
    return {held.id: grams for held, grams in holds.short(session, targets).items()}


def request_short(session: Session, request: PrintRequest) -> dict[int, int]:
    """How short the request's choices with grams are, by choice ID, while it holds
    filament; empty otherwise."""
    if request.status not in pipeline.HOLDING:
        return {}
    every = short(session)
    return {c.id: every[c.id] for c in request.choices if c.id in every}


def available(session: Session, choice: FilamentChoice) -> int:
    """The grams not held of the product the choice would be held on (0 with none)."""
    found = product_id(session, choice)
    return 0 if found is None else holds.product_available(session, found)
