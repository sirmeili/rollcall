"""Use by product (#382): grams used and filament cost over the range, per product, and
grouped by filament line or by material.

A product's filament line is its catalog link's, else the one its tag's material ID gives
(`catalog_links.filament_line`). A product with no known line groups under its material (its
filament type), so it is never left out. Each list is most used first, then by name.
"""

from collections import defaultdict
from dataclasses import dataclass, field

from sqlalchemy.orm import Session

from rollcall.db.models import Product, Spool
from rollcall.services.catalog_links import filament_line
from rollcall.services.filament_cost import Tally


@dataclass(frozen=True)
class ProductUse:
    product: Product
    used: Tally


@dataclass(frozen=True)
class GroupUse:
    """A filament line's or material's use; `name` is the line or the material."""

    name: str
    used: Tally


@dataclass(frozen=True)
class UseByProduct:
    products: list[ProductUse] = field(default_factory=list)
    lines: list[GroupUse] = field(default_factory=list)
    materials: list[GroupUse] = field(default_factory=list)


class ByProduct:
    """Adds up each spool's use by its product."""

    def __init__(self, session: Session) -> None:
        self._session = session
        self._products: dict[int, ProductUse] = {}

    def add(self, spool: Spool, grams: float, *, provisional: bool) -> None:
        product = spool.product
        found = self._products.get(product.id)
        if found is None:
            found = self._products[product.id] = ProductUse(product, Tally())
        found.used.add_spool(grams, spool, provisional=provisional)

    def result(self) -> UseByProduct:
        products = sorted(
            self._products.values(), key=lambda p: (-p.used.grams, p.product.display_name)
        )
        lines: dict[str, Tally] = defaultdict(Tally)
        materials: dict[str, Tally] = defaultdict(Tally)
        for found in products:
            line = filament_line(self._session, found.product)
            lines[line or found.product.filament_type].merge(found.used)
            materials[found.product.filament_type].merge(found.used)
        return UseByProduct(products, _groups(lines), _groups(materials))


def _groups(found: dict[str, Tally]) -> list[GroupUse]:
    return sorted(
        (GroupUse(name, used) for name, used in found.items()),
        key=lambda g: (-g.used.grams, g.name),
    )
