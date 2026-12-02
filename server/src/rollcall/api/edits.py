"""Changes from the web app (Editor and up): spools, manual actions and entry, products."""

from datetime import datetime, timedelta

from fastapi import APIRouter, HTTPException, status

from rollcall.api.read_schemas import ProductDetail, SpoolDetail, SpoolRow
from rollcall.api.spool_holders import HolderReader, Holding, spool_held
from rollcall.api.views import event_out, product_detail, spool_detail, spool_row
from rollcall.api.write_schemas import (
    ActionResult,
    BulkLocation,
    ManualAction,
    ManualSpool,
    ProductCreate,
    ProductUpdate,
    SpoolUpdate,
)
from rollcall.auth import DbSession, Editor, Principal, forbidden, problems
from rollcall.db.models import Product, Spool
from rollcall.db.types import utcnow
from rollcall.domain.enums import EventType, Role
from rollcall.services import edits, grams, queries
from rollcall.services.catalog_links import ColorTaken, UnknownColor, set_manual

router = APIRouter(tags=["edits"])

# Allowance for a phone clock that runs a little fast.
CLOCK_SKEW = timedelta(minutes=5)


def _when(value: datetime | None) -> datetime:
    now = utcnow()
    if value is None:
        return now
    if value > now + CLOCK_SKEW:
        raise HTTPException(status.HTTP_422_UNPROCESSABLE_CONTENT, "time is in the future")
    return value


def _spool(session: DbSession, spool_id: int) -> Spool:
    spool = session.get(Spool, spool_id)
    if spool is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such spool")
    return spool


def _product(session: DbSession, product_id: int) -> Product:
    product = session.get(Product, product_id)
    if product is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such product")
    return product


def _check_pcts(product: Product) -> None:
    """An almost-gone % other than 0 (off) must be lower than the nearly-out %."""
    if product.almost_gone_pct and product.almost_gone_pct >= product.nearly_out_pct:
        raise HTTPException(
            status.HTTP_422_UNPROCESSABLE_CONTENT,
            "The almost-gone % must be lower than the nearly-out %, or 0 for off.",
        )


def _detail(
    session: DbSession, spool: Spool, holding: HolderReader, caller: Principal
) -> SpoolDetail:
    session.refresh(spool)
    held = spool_held(session, spool, holding, caller)
    return spool_detail(spool, queries.spool_events(session, spool), held)


GRAMS_FIELDS = frozenset({"net_weight_g", "grams_left_g"})
CLEARABLE_PRODUCT_FIELDS = frozenset({"default_price_minor"})


@router.patch("/spools/{spool_id}", response_model=SpoolDetail)
def update_spool(
    spool_id: int, body: SpoolUpdate, caller: Editor, session: DbSession, holding: Holding
) -> SpoolDetail:
    """Edit location, notes and the spool price (null clears it), and (Admins only) net
    weight and grams left. Fields left out of the body are not changed. Grams and the price
    are changed in place: no event, no undo (ADR-0019)."""
    sent = body.model_fields_set
    if sent & GRAMS_FIELDS and caller.role is not Role.ADMIN:
        raise forbidden("only Admins can edit net weight and grams left")
    spool = _spool(session, spool_id)
    if sent & GRAMS_FIELDS:
        _set_grams(spool, body)
    for name in sent - GRAMS_FIELDS:
        setattr(spool, name, getattr(body, name))
    session.commit()
    return _detail(session, spool, holding, caller)


def _set_grams(spool: Spool, body: SpoolUpdate) -> None:
    sent = body.model_fields_set
    if "grams_left_g" in sent and body.grams_left_g is None:
        raise problems({"grams_left_g": "Grams left can't be cleared."})
    found = grams.set_by_hand(
        spool,
        body.net_weight_g if "net_weight_g" in sent else spool.net_weight_g,
        body.grams_left_g if "grams_left_g" in sent else spool.grams_left_g,
    )
    if found:
        raise problems(found)


@router.patch("/spools", response_model=list[SpoolRow])
def move_spools(body: BulkLocation, _: Editor, session: DbSession) -> list[SpoolRow]:
    """Set the location of several spools; all must exist, or nothing changes."""
    try:
        spools = edits.set_location(session, body.spool_ids, body.location)
    except edits.NotFound as exc:
        raise HTTPException(status.HTTP_404_NOT_FOUND, str(exc)) from exc
    session.commit()
    return [spool_row(s) for s in spools]


@router.post("/spools/{spool_id}/events", response_model=ActionResult)
def manual_action(
    spool_id: int, body: ManualAction, caller: Editor, session: DbSession, holding: Holding
) -> ActionResult:
    """Record received, opened or empty by hand, with the same rules as a scan."""
    spool = _spool(session, spool_id)
    result = edits.record_action(
        session,
        spool,
        EventType(body.action.value),
        _when(body.occurred_at),
        user_id=caller.user_id,
        machine_token_id=caller.token_id,
    )
    session.commit()
    return ActionResult(
        outcome=result.step.outcome.value,
        event=event_out(result.event),
        spool=_detail(session, spool, holding, caller),
    )


@router.post("/spools", response_model=SpoolDetail, status_code=status.HTTP_201_CREATED)
def add_spool(
    body: ManualSpool, caller: Editor, session: DbSession, holding: Holding
) -> SpoolDetail:
    """Manual entry: a placeholder spool, recorded as received, linked to its tag on the
    first scan of that product."""
    product = _product(session, body.product_id)
    spool = edits.add_placeholder(
        session,
        product,
        _when(body.received_at),
        user_id=caller.user_id,
        machine_token_id=caller.token_id,
        location=body.location,
        notes=body.notes,
    )
    session.commit()
    return _detail(session, spool, holding, caller)


@router.post("/products", response_model=ProductDetail, status_code=status.HTTP_201_CREATED)
def add_product(body: ProductCreate, _: Editor, session: DbSession) -> ProductDetail:
    """A provisional product, merged into the real one when one of its tags is scanned."""
    product = Product(**body.model_dump(), provisional=True)
    _check_pcts(product)
    session.add(product)
    session.commit()
    return product_detail(product)


@router.patch("/products/{product_id}", response_model=ProductDetail)
def update_product(
    product_id: int, body: ProductUpdate, caller: Editor, session: DbSession
) -> ProductDetail:
    """Set the display name, low-stock threshold, nearly-out %, almost-gone % or default
    price (null clears the price), or link the product to a catalog color by hand (null
    clears that link). Fields left out are not changed. The almost-gone % is checked against
    the nearly-out % the change leaves. The price is changed in place, with no history."""
    product = _product(session, product_id)
    for name in body.model_fields_set - {"catalog_color"}:
        value = getattr(body, name)
        if value is None and name not in CLEARABLE_PRODUCT_FIELDS:
            raise HTTPException(status.HTTP_422_UNPROCESSABLE_CONTENT, f"{name} cannot be null")
        setattr(product, name, value)
    _check_pcts(product)
    if "catalog_color" in body.model_fields_set:
        try:
            set_manual(
                session,
                product,
                body.catalog_color,
                caller.user_id,
                utcnow(),
                machine_token_id=caller.token_id,
            )
        except UnknownColor:
            raise HTTPException(
                status.HTTP_422_UNPROCESSABLE_CONTENT, "no such catalog color"
            ) from None
        except ColorTaken as error:
            raise HTTPException(status.HTTP_422_UNPROCESSABLE_CONTENT, str(error)) from None
    session.commit()
    return product_detail(product)
