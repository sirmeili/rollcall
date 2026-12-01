"""Inventory, products and spools: what is on the shelf (Viewer and up)."""

from typing import Annotated

from fastapi import APIRouter, HTTPException, Query, status

from rollcall.api.read_schemas import (
    Page,
    ProductDetail,
    ProductSummary,
    SpoolDetail,
    SpoolRow,
)
from rollcall.api.spool_holders import Holding, spool_held
from rollcall.api.views import product_detail, product_summary, spool_detail, spool_row
from rollcall.auth import DbSession, Viewer
from rollcall.db.models import Product, Spool
from rollcall.services import holds, queries, shopping_list
from rollcall.services.queries import InventorySort, SpoolFilter

router = APIRouter(tags=["stock"])

Limit = Annotated[int, Query(ge=1, le=200)]
Offset = Annotated[int, Query(ge=0)]
StateName = Annotated[str, Query(pattern="^(sealed|open|empty|unknown)$")]


@router.get("/inventory", response_model=list[ProductSummary])
def get_inventory(
    _: Viewer,
    session: DbSession,
    filament_type: Annotated[
        str | None, Query(alias="type", max_length=32, description="Filament type, e.g. PLA")
    ] = None,
    sort: InventorySort = InventorySort.NAME,
) -> list[ProductSummary]:
    """Spool counts per product, with low-stock flags, each open spool's remaining % and its
    grams not held. Low stock: sealed count at or below the product's threshold, when the
    threshold is above 0. Nearly out: an open spool's AMS % at or below the product's
    nearly-out %."""
    items = queries.inventory(session, filament_type=filament_type, sort=sort)
    ids = [item.product.id for item in items]
    grams = holds.product_grams(session, ids)
    on_order = shopping_list.on_order_by_product(session, ids)
    return [
        product_summary(item, grams[i], on_order[i]) for item, i in zip(items, ids, strict=True)
    ]


@router.get("/products", response_model=list[ProductDetail])
def list_products(_: Viewer, session: DbSession) -> list[ProductDetail]:
    return [product_detail(p) for p in queries.products(session)]


@router.get("/products/{product_id}", response_model=ProductSummary)
def get_product(product_id: int, _: Viewer, session: DbSession) -> ProductSummary:
    product = session.get(Product, product_id)
    if product is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such product")
    grams = holds.product_grams(session, [product.id])[product.id]
    on_order = shopping_list.on_order_by_product(session, [product.id])[product.id]
    return product_summary(queries.product_counts(session, product), grams, on_order)


@router.get("/spools", response_model=Page[SpoolRow])
def list_spools(
    _: Viewer,
    session: DbSession,
    state: Annotated[list[StateName] | None, Query()] = None,
    product_id: int | None = None,
    filament_type: Annotated[
        str | None, Query(alias="type", max_length=32, description="Filament type, e.g. PLA")
    ] = None,
    location: Annotated[str | None, Query(max_length=100)] = None,
    q: Annotated[str | None, Query(max_length=100, description="Search text")] = None,
    limit: Limit = 50,
    offset: Offset = 0,
) -> Page[SpoolRow]:
    """Spools, newest first. `state` may be repeated; search matches product name, filament
    type, location and notes."""
    spool_filter = SpoolFilter(
        states=tuple(state or ()),
        product_id=product_id,
        filament_type=filament_type,
        location=location,
        search=q,
    )
    items, total = queries.spools(session, spool_filter, limit=limit, offset=offset)
    return Page[SpoolRow](
        items=[spool_row(s) for s in items], total=total, limit=limit, offset=offset
    )


@router.get("/spools/{spool_id}", response_model=SpoolDetail)
def get_spool(spool_id: int, caller: Viewer, session: DbSession, holding: Holding) -> SpoolDetail:
    """A spool with its tags, events and held grams; the requests holding it go only to
    Editors and Admins."""
    spool = session.get(Spool, spool_id)
    if spool is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such spool")
    held = spool_held(session, spool, holding, caller)
    return spool_detail(spool, queries.spool_events(session, spool), held)
