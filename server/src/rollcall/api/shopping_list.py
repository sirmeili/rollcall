"""The shopping list as the MCP tools use it: reading what to buy and why, and adding to it by
hand.

The Rust front door answers the shopping list's routes, in `server-rs/src/shopping_list/`, with
the same models. A change to one is made in both.
"""

from fastapi import Request

from rollcall.api.shopping_schemas import (
    HandReasonIn,
    ShoppingListOut,
)
from rollcall.api.shopping_views import find_product, list_out
from rollcall.auth import DbSession, Editor, Viewer, problems
from rollcall.db.types import utcnow
from rollcall.services import shopping_list
from rollcall.services.catalog_links import UnknownColor


def read(caller: Viewer, session: DbSession, request: Request) -> ShoppingListOut:
    """Each product to buy, as one item with its reasons and recent history, grouped by the
    filament line of its catalog link, then the products not in the catalog. The grams the
    print requests holding filament are short of it are added up and rounded up to spools
    once, by the item's size; a low-stock product needs threshold - sealed + 1 spools on top;
    spools added by hand add to that. A request is named only for people who may see it. A
    dismissed item is under dismissed while its need is at or below the need it was
    dismissed at."""
    return list_out(session, request, caller)


def add_by_hand(
    body: HandReasonIn, caller: Editor, session: DbSession, request: Request
) -> ShoppingListOut:
    """Add spools to a product's item by hand, as a reason of its own. A catalog color with
    no linked product gets a provisional "From the catalog" product, linked to it by hand by
    the caller. Answers the list as it now stands."""
    now = utcnow()
    if body.product_id is not None:
        product = find_product(session, body.product_id)
    else:
        try:
            product = shopping_list.product_for_color(
                session, body.catalog_color, caller.user_id, now, machine_token_id=caller.token_id
            )
        except UnknownColor:
            raise problems({"catalog_color": "No such catalog color."}) from None
    shopping_list.add_by_hand(
        session, product, body.spools, caller.user_id, now, machine_token_id=caller.token_id
    )
    session.commit()
    return list_out(session, request, caller)
