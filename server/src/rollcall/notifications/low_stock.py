"""Low stock: when the database poll sees a product go from not low to low stock, a
notification to each person the resolver tells, about Inventory searched for the product."""

from collections.abc import Sequence
from urllib.parse import quote

from sqlalchemy.orm import Session

from rollcall.domain.enums import NotificationKind
from rollcall.notifications.notification import Notification
from rollcall.notifications.notifier import Notifier
from rollcall.poll import Changes
from rollcall.services.stock_snapshot import ProductState

LOW_STOCK_SUBJECT = "Low stock: {product}"
LOW_STOCK_SENTENCE = "{product} is low: {sealed} left."
ON_ORDER_ONE = "1 spool is on order but isn't in stock yet."
ON_ORDER_MANY = "{n} spools are on order but aren't in stock yet."
OPEN_INVENTORY = "Open Inventory"


def _sentence(product: ProductState) -> str:
    """How many Sealed spools are left and, when any are, how many are on order. On order
    never stops the notification, so a late or lost order isn't hidden."""
    sealed = f"{product.sealed} Sealed spool{'' if product.sealed == 1 else 's'}"
    sentence = LOW_STOCK_SENTENCE.format(product=product.name, sealed=sealed)
    if product.on_order == 1:
        return f"{sentence} {ON_ORDER_ONE}"
    if product.on_order > 1:
        return f"{sentence} {ON_ORDER_MANY.format(n=product.on_order)}"
    return sentence


def low_stock(products: Sequence[ProductState]) -> list[Notification]:
    """One notification per product."""
    return [
        Notification(
            NotificationKind.LOW_STOCK,
            subject=LOW_STOCK_SUBJECT.format(product=product.name),
            sentence=_sentence(product),
            # Inventory, searched for the product.
            path=f"/?q={quote(product.name, safe='')}",
            link_text=OPEN_INVENTORY,
        )
        for product in products
    ]


class LowStockNotifications:
    """The poll's listener that notifies about products that became low stock."""

    def __init__(self, notifier: Notifier) -> None:
        self._notifier = notifier

    def __call__(self, session: Session, changes: Changes) -> None:
        if changes.became_low:
            self._notifier.send(session, lambda: low_stock(changes.became_low))
