"""The catalog as the MCP tools read it: local copies of the Open Filament Database's Bambu Lab
colors, with the household's products beside them.

The Rust front door answers GET /api/v1/catalog, in `server-rs/src/catalog/read.rs`, with the
same models. A change to one is made in both. It also downloads the catalog.
"""

from datetime import datetime

from fastapi import Request
from pydantic import BaseModel

from rollcall.app_settings.store import SettingsStore
from rollcall.auth import DbSession, Viewer
from rollcall.services.catalog_read import read_catalog


class SimilarColorOut(BaseModel):
    product_id: int
    name: str
    hex: str
    material: str
    delta_e: float
    sealed: int
    open: int
    different_material: bool


class OwnedProductOut(BaseModel):
    product_id: int
    name: str
    hex: str
    material: str
    # tag (automatic) or hand (manual)
    how: str
    sealed: int
    open: int


class LinkedProductOut(BaseModel):
    product_id: int
    name: str


class CatalogColorOut(BaseModel):
    uuid: str
    name: str
    hexes: list[str]
    discontinued: bool
    multi_color: bool
    # A multi-color one whose colors blend along the filament, not side by side.
    gradient: bool
    # The 5-digit number Bambu Lab sells it under; null when OFDB has none.
    bambu_code: str | None
    # In-stock products within the cutoff and not linked to it, closest first; empty for a
    # multi-color one.
    similar: list[SimilarColorOut]
    # A product linked to it has a Sealed or Open spool.
    owned: bool
    # Its linked products with a Sealed or Open spool, by name.
    owned_products: list[OwnedProductOut]
    # Its linked products with none in stock, by name.
    linked_none_in_stock: list[LinkedProductOut]
    # Spools on order, added up over its linked products; it never makes it owned.
    on_order: int


class FilamentLineOut(BaseModel):
    uuid: str
    name: str
    material: str
    colors: list[CatalogColorOut]


class CatalogOut(BaseModel):
    lines: list[FilamentLineOut]
    synced: bool
    dataset_version: str | None
    last_success_at: datetime | None
    cutoff: float
    # Syncs have failed for 14 days since the last success.
    out_of_date: bool
    # The store Find in store searches, without a trailing slash.
    store_address: str


def read(_: Viewer, session: DbSession, request: Request) -> CatalogOut:
    """Every filament line with its catalog colors. Search and filters run in the web app
    over this one answer, which is small (about 300 catalog colors)."""
    store: SettingsStore = request.app.state.settings_store
    catalog = read_catalog(session, store.similarity_cutoff(), store.store_address())
    return CatalogOut.model_validate(catalog, from_attributes=True)
