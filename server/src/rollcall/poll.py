"""The database poll (ADR-0009): every few seconds, read what stock looks like and hand what
changed since the last poll to whoever acts on it (notifications, Home Assistant events).

It always runs, whether or not Home Assistant is set up. The first poll after start only
records where things stand, so a restart tells nobody about what was already so.
"""

import logging
import threading
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from datetime import datetime, timedelta

from sqlalchemy.orm import Session, sessionmaker

from rollcall.db.models import Spool
from rollcall.db.types import utcnow
from rollcall.printer.report import slot_name
from rollcall.services.queries import nearly_out_in_ams
from rollcall.services.stock_snapshot import ProductState, product_states

logger = logging.getLogger(__name__)

POLL_SECONDS = 5.0
STOP_TIMEOUT = 5.0
# After Nearly out notifies about a spool, how long it stays quiet about it, however its
# reading moves.
QUIET_FOR = timedelta(hours=24)


@dataclass(frozen=True)
class NearlyOutSpool:
    """A spool in an AMS that is nearly out, and where it is loaded."""

    id: int
    product: str
    # Where it is loaded: "AMS 1, slot 2 on P1S".
    slot: str
    remaining_pct: int

    @classmethod
    def of(cls, spool: Spool) -> "NearlyOutSpool":
        # Normally in one slot; if a stale one lingers, the latest report wins.
        slot = max(spool.slots, key=lambda s: s.updated_at)
        where = f"{slot_name(slot.ams_index, slot.tray_index)} on {slot.printer.name}"
        # Never None: a spool is nearly out only once the AMS has reported its remaining %.
        left = spool.remaining_pct or 0
        return cls(spool.id, spool.product.display_name, where, left)


@dataclass(frozen=True)
class Changes:
    """What changed since the last poll."""

    # Products that went from not low to low stock.
    became_low: tuple[ProductState, ...] = ()
    # Spools in an AMS that went from not nearly out to nearly out.
    became_nearly_out: tuple[NearlyOutSpool, ...] = ()

    def __bool__(self) -> bool:
        return bool(self.became_low or self.became_nearly_out)


# Acts on the changes, reading anything else it needs in the poll's session.
Listener = Callable[[Session, Changes], None]


class StockWatch:
    """Where things stood at the last poll, to tell what changed. Not thread-safe."""

    def __init__(self) -> None:
        # The products low and the spools nearly out at the last poll, by ID. The first poll
        # (`_low` still None) only records them.
        self._low: set[int] | None = None
        self._nearly_out: set[int] = set()

    def changes(self, session: Session, now: datetime) -> Changes:
        """What changed since the last poll. A spool that became nearly out is reported only
        if Nearly out hasn't notified about it in the last 24 hours; when it is, `now` is
        saved on the spool as when it last did, committed before it is reported."""
        low_now = [p for p in product_states(session) if p.low_stock]
        nearly_out_now = nearly_out_in_ams(session)
        low_before = self._low
        changes = Changes()
        if low_before is not None:
            crossed = [s for s in nearly_out_now if s.id not in self._nearly_out]
            told = [s for s in crossed if _quiet(s.nearly_out_notified_at, now)]
            changes = Changes(
                became_low=tuple(p for p in low_now if p.id not in low_before),
                became_nearly_out=tuple(NearlyOutSpool.of(s) for s in told),
            )
            for spool in told:
                spool.nearly_out_notified_at = now
            if told:
                session.commit()
        self._low = {p.id for p in low_now}
        self._nearly_out = {s.id for s in nearly_out_now}
        return changes


def _quiet(notified_at: datetime | None, now: datetime) -> bool:
    """Whether a level last notified at `notified_at` may notify again."""
    return notified_at is None or now - notified_at > QUIET_FOR


class Poll:
    def __init__(
        self,
        session_factory: sessionmaker[Session],
        listeners: Sequence[Listener],
        *,
        poll_seconds: float = POLL_SECONDS,
        clock: Callable[[], datetime] = utcnow,
    ) -> None:
        self._sessions = session_factory
        self._clock = clock
        self._listeners = tuple(listeners)
        self._poll_seconds = poll_seconds
        self._watch = StockWatch()
        self._lock = threading.Lock()
        self._stopping = threading.Event()
        self._thread: threading.Thread | None = None

    def start(self) -> None:
        self._thread = threading.Thread(target=self._run, name="poll", daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stopping.set()
        if self._thread is not None:
            self._thread.join(STOP_TIMEOUT)

    def _run(self) -> None:
        while not self._stopping.is_set():
            self.step()
            self._stopping.wait(self._poll_seconds)

    def step(self) -> None:
        """One poll: see what changed and hand it to each listener. One at a time."""
        with self._lock:
            try:
                with self._sessions() as session:
                    changes = self._watch.changes(session, self._clock())
                    if changes:
                        self._tell(session, changes)
            except Exception:
                logger.exception("database poll: could not read the database")

    def _tell(self, session: Session, changes: Changes) -> None:
        for listener in self._listeners:
            try:
                listener(session, changes)
            except Exception:
                logger.exception("database poll: %r failed", listener)
