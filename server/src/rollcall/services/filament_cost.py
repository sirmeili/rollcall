"""Filament cost (#89): grams used priced at each spool's cost per gram.

A spool's cost per gram is its price (its own, else its product's default) over its net
weight. A spool with no price or no net weight has none: its grams are counted as grams with
no price, so a total reads as the known cost plus those grams, never as free filament.

Prices are read live, so changing a spool's price changes past costs. The request and job
costs add up grams used (`grams_used.reconcile`) with `Tally`, as the stats do in the Rust front
door (`server-rs/src/stats/tally.rs`).
"""

from collections.abc import Iterable
from dataclasses import dataclass

from rollcall.db.models import Spool
from rollcall.services.prices import effective_price


@dataclass(frozen=True)
class SpoolUse:
    """Grams used on one spool, and whether the figure is provisional (the spool isn't
    Empty yet)."""

    spool: Spool
    grams: float
    provisional: bool


def cost_per_gram(spool: Spool) -> float | None:
    """The spool's price per gram, in minor units; None when its price or net weight is
    unknown."""
    price = effective_price(spool)
    if price is None or not spool.net_weight_g:
        return None
    return price.minor / spool.net_weight_g


@dataclass
class Tally:
    """Grams used and their filament cost added up, and whether any of it is provisional
    (on a spool not yet Empty, shown as "about")."""

    grams: float = 0.0
    provisional: bool = False
    # The cost of the grams on priced spools, in minor units of the currency setting.
    known_minor: float = 0.0
    # The grams on spools with no cost per gram.
    unpriced_grams: float = 0.0

    def add(self, grams: float, per_gram: float | None, *, provisional: bool) -> None:
        """Add grams used on a spool with cost per gram `per_gram` (None: unknown)."""
        self.grams += grams
        self.provisional = self.provisional or provisional
        if per_gram is None:
            self.unpriced_grams += grams
        else:
            self.known_minor += grams * per_gram

    def merge(self, other: "Tally") -> None:
        """Add another tally to this one."""
        self.grams += other.grams
        self.provisional = self.provisional or other.provisional
        self.known_minor += other.known_minor
        self.unpriced_grams += other.unpriced_grams

    def add_spool(self, use: SpoolUse) -> None:
        """Add grams used on a spool, priced at its cost per gram."""
        self.add(use.grams, cost_per_gram(use.spool), provisional=use.provisional)


def added_up(tallies: Iterable[Tally]) -> Tally | None:
    """The tallies added up, such as a request's print jobs' costs; None when there are
    none."""
    found: Tally | None = None
    for tally in tallies:
        found = found or Tally()
        found.merge(tally)
    return found
