"""Catalog links: each product's tie to its catalog color (ADR-0016).

A link stores the catalog color's OFDB UUID. It is automatic when worked out from the
product's tag IDs, or manual when set by a person; the effective link is the manual one if
set, otherwise the automatic one.

The Rust front door works out the automatic links, and moves manual links along OFDB's merges
(`moved_from`), in `server-rs/src/products/links.rs`. Here links are read, and a product made
from a catalog color is linked to it by hand. The two have the same rules for that: a change to
one is made in both.

A manual link whose color has left the catalog is kept, and reads as no longer in the catalog.
Only link columns are written here: never other product fields, spools, tags or events. Setting a
link is a stock change (ADR-0020): what a catalog color choice is held on may move.
"""

from collections import defaultdict
from dataclasses import dataclass, field
from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session, object_session

from rollcall.db.catalog_models import (
    CatalogFilament,
    CatalogSize,
    CatalogVariant,
)
from rollcall.db.models import MachineToken, Product, User
from rollcall.services import stock_changes
from rollcall.services.made_by import made_by

TAG = "tag"
HAND = "hand"
# Where a session keeps the index it loaded, so a list of products loads it once.
_INDEX_KEY = "catalog_index"


@dataclass(frozen=True)
class IndexedColor:
    uuid: str
    name: str
    line: str
    # RRGGBB, the main color first.
    hexes: list[str]
    bambu_code: str | None


@dataclass
class CatalogIndex:
    """The catalog colors, their Bambu codes and OFDB's merges, loaded once."""

    colors: dict[str, IndexedColor] = field(default_factory=dict)
    # An old UUID to the catalog colors that list it in `moved_from`.
    moved: dict[str, list[str]] = field(default_factory=dict)


def load_index(session: Session) -> CatalogIndex:
    lines = {
        uuid: name
        for uuid, name in session.execute(select(CatalogFilament.uuid, CatalogFilament.name))
    }
    codes: dict[str, set[str]] = defaultdict(set)
    for variant_uuid, code in session.execute(
        select(CatalogSize.variant_uuid, CatalogSize.article_number).where(
            CatalogSize.article_number.is_not(None)
        )
    ):
        codes[variant_uuid].add(code)
    index = CatalogIndex()
    for variant in session.scalars(select(CatalogVariant)):
        # A color whose sizes disagree has no Bambu code.
        own = codes.get(variant.uuid, set())
        code = next(iter(own)) if len(own) == 1 else None
        index.colors[variant.uuid] = IndexedColor(
            uuid=variant.uuid,
            name=variant.name,
            line=lines[variant.filament_uuid],
            hexes=[variant.color_hex, *variant.extra_hexes],
            bambu_code=code,
        )
        for old in variant.moved_from:
            index.moved.setdefault(old, []).append(variant.uuid)
    return index


def _session_index(session: Session) -> CatalogIndex:
    index = session.info.get(_INDEX_KEY)
    if index is None:
        index = session.info[_INDEX_KEY] = load_index(session)
    return index


def forget_index(session: Session) -> None:
    """Drop the session's loaded index, after the catalog or a link changes."""
    session.info.pop(_INDEX_KEY, None)


# --- Setting links -----------------------------------------------------------------------


def _relinked(session: Session) -> None:
    """Links were set: drop the loaded index, and note a stock change."""
    forget_index(session)
    stock_changes.changed(session)


class UnknownColor(LookupError):
    """No catalog color has this UUID."""


class ColorTaken(ValueError):
    """Another product is already linked to this catalog color."""

    def __init__(self, other: Product) -> None:
        super().__init__(f"{other.display_name} is already linked to that color.")
        self.other = other


def linked_products(session: Session, uuid: str) -> list[Product]:
    """The products whose effective link is this catalog color, oldest first. A manual link
    is refused while another product has it, but automatic links can still share one."""
    index = _session_index(session)
    query = select(Product).order_by(Product.created_at, Product.id)
    return [p for p in session.scalars(query) if effective_uuid(p, index) == uuid]


def linked_product(session: Session, uuid: str) -> Product | None:
    """The product a catalog color is linked to, following OFDB's merge of the color as
    manual links do. Should automatic links give it several, the oldest."""
    index = _session_index(session)
    moved = index.moved.get(uuid, [])
    if uuid not in index.colors and len(moved) == 1:
        uuid = moved[0]
    return next(iter(linked_products(session, uuid)), None)


def set_manual(
    session: Session,
    product: Product,
    uuid: str | None,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> None:
    """Link the product to a catalog color by hand, or clear its manual link (None). A color
    is the link of at most one product: one another product has is refused (ColorTaken)."""
    if uuid is None:
        product.catalog_manual_uuid = product.catalog_manual_by = None
        product.catalog_manual_token_id = None
        product.catalog_manual_at = None
        product.catalog_manual_line = product.catalog_manual_name = None
    else:
        color = _session_index(session).colors.get(uuid)
        if color is None:
            raise UnknownColor(uuid)
        other = next((p for p in linked_products(session, uuid) if p.id != product.id), None)
        if other is not None:
            raise ColorTaken(other)
        product.catalog_manual_uuid = uuid
        product.catalog_manual_by = user_id
        product.catalog_manual_token_id = machine_token_id
        product.catalog_manual_at = now
        product.catalog_manual_line, product.catalog_manual_name = color.line, color.name
    _relinked(session)


# --- Reading a link ----------------------------------------------------------------------


@dataclass(frozen=True)
class CatalogLink:
    # The catalog color; None when it is no longer in the catalog.
    color: IndexedColor | None
    how: str
    linked_by: str | None
    linked_at: datetime | None
    # For a manual link to a color the catalog has dropped: what it was.
    was_line: str | None
    was_name: str | None
    # The product's tag gives a catalog color, so clearing a manual link goes back to it.
    tag_link_exists: bool


def effective_uuid(product: Product, index: CatalogIndex) -> str | None:
    """The catalog color a product is linked to, if it is in the catalog. A manual link to
    a dropped color gives None: it does not fall back to the automatic one."""
    uuid = product.catalog_manual_uuid or product.catalog_auto_uuid
    return uuid if uuid in index.colors else None


def catalog_link(product: Product) -> CatalogLink | None:
    """The product's link as its reads show it, or None when it has none."""
    session = object_session(product)
    if session is None:  # pragma: no cover - every product read is from a session
        return None
    index = _session_index(session)
    auto = index.colors.get(product.catalog_auto_uuid or "")
    if product.catalog_manual_uuid is None:
        if auto is None:
            return None
        return CatalogLink(auto, TAG, None, None, None, None, tag_link_exists=True)
    color = index.colors.get(product.catalog_manual_uuid)
    user = session.get(User, product.catalog_manual_by) if product.catalog_manual_by else None
    token_id = product.catalog_manual_token_id
    token = session.get(MachineToken, token_id) if token_id else None
    return CatalogLink(
        color=color,
        how=HAND,
        linked_by=made_by(user, token),
        linked_at=product.catalog_manual_at,
        was_line=None if color else product.catalog_manual_line,
        was_name=None if color else product.catalog_manual_name,
        tag_link_exists=auto is not None,
    )
