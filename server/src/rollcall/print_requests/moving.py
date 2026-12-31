"""Moving a request along the pipeline.

Each move is one transaction (ADR-0023): once it has committed, the notifications go to the
notifier, and the request is answered as the caller sees it, with any move the retry made
before the commit.
"""

from rollcall.auth import Principal
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests import filament
from rollcall.print_requests.access import movers
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.views import RequestDetail
from rollcall.services.made_by import MadeBy


class Moving(Core):
    def move(
        self,
        caller: Principal,
        request_id: int,
        from_status: RequestStatus,
        to_status: RequestStatus,
        grams: dict[int, int] | None = None,
        note: str = "",
    ) -> RequestDetail:
        """Move the request from the status the caller saw it in. STALE when it has
        moved on, FORBIDDEN when the pipeline has no such move for the caller."""
        self.check(caller, Gate.MOVE)
        found = self._find(caller, request_id)
        now = self._parts.clock.now()
        moved = filament.make_move(
            self._session,
            found,
            expected=from_status,
            to_status=to_status,
            grams=grams or {},
            movers=movers(caller, found),
            by=MadeBy.of(caller),
            note=note,
            now=now,
        )
        return self._saved(caller, found, self._notify_moved(moved))
