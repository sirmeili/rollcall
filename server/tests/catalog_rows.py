"""A small catalog in the database, as a sync stores it, for tests of what is still in Python and
reads it. The Rust front door (`server-rs/`) downloads the catalog and links products to it."""

from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.db.catalog_models import (
    CatalogBrand,
    CatalogFilament,
    CatalogSize,
    CatalogSource,
    CatalogSync,
    CatalogVariant,
    SyncResult,
)
from rollcall.db.types import utcnow

VERSION = "2026.11.14"
# The tag IDs that a sync links to Black.
BLACK_TAG = ("GFA00", "A00-K0")


def fill(session: Session) -> None:
    """Two filament lines: PLA Basic with Black, Jade White and a two-color gradient, and PETG HF
    with a discontinued Cream."""
    session.add(CatalogBrand(uuid="bambu", name="Bambu Lab"))
    session.flush()
    session.add_all(
        [
            _line("fil-pla-basic", 0, "PLA Basic", "PLA"),
            _line("fil-petg-hf", 1, "PETG HF", "PETG"),
        ]
    )
    session.flush()
    session.add_all(
        [
            color("var-black", 0, "Black", "000000"),
            color("var-jade", 1, "Jade White", "FFFFFF"),
            color("var-gradient", 2, "Arctic Whisper", "9CDBD9", extra_hexes=["FFFFFF"]),
            color("var-cream", 3, "Cream", "F3E0B8", line="fil-petg-hf", discontinued=True),
        ]
    )
    session.flush()
    session.add_all(
        [
            _size("size-black-refill", refill=True, article_number="10101"),
            _size("size-black-spool"),
        ]
    )
    record_sync(session, SyncResult.UPDATED)


def drop_jade_white(session: Session) -> None:
    """The next day's sync: Jade White is gone from the catalog."""
    session.delete(session.get_one(CatalogVariant, "var-jade"))
    session.flush()


def color(
    uuid: str, position: int, name: str, hex_: str, line: str = "fil-pla-basic", **more: object
) -> CatalogVariant:
    return CatalogVariant(
        uuid=uuid, filament_uuid=line, position=position, name=name, color_hex=hex_, **more
    )


def record_sync(session: Session, result: SyncResult, at: datetime | None = None) -> None:
    """A sync of OFDB's export that ended with this result."""
    at = at or utcnow()
    session.add(
        CatalogSync(
            source=CatalogSource.OFDB,
            started_at=at,
            finished_at=at,
            result=result,
            dataset_version=None if result is SyncResult.FAILED else VERSION,
        )
    )
    session.flush()


def _line(uuid: str, position: int, name: str, material: str) -> CatalogFilament:
    return CatalogFilament(
        uuid=uuid, brand_uuid="bambu", position=position, name=name, material=material
    )


def _size(uuid: str, **more: object) -> CatalogSize:
    return CatalogSize(uuid=uuid, variant_uuid="var-black", filament_weight=1000, **more)
