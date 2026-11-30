"""Marking a request Next to print on a printer, and setting its job count (#353).

For signed-in Editors and Admins only; tokens are refused, since each change records who
made it. Each names the status the caller saw the request in, and is refused STALE when it
has moved on, FORBIDDEN when the request isn't in a status that allows it, and INVALID for
a printer that doesn't exist or a job count out of range (or, when marking, not above the
jobs already finished). Nothing is saved when it is refused, and no one is notified. A job
count lowered to the jobs finished, or below, moves the request to Done (#355), which
notifies.
"""

from rollcall.auth import Principal
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests import printing
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.views import RequestDetail


class Marking(Core):
    def mark_next_to_print(
        self,
        caller: Principal,
        request_id: int,
        printer_id: int,
        *,
        seen: RequestStatus,
        job_count: int | None = None,
    ) -> RequestDetail:
        """Mark the request Next to print on the printer, replacing its mark, with the job
        count (1 unless given)."""
        user = self.check(caller, Gate.PRINTING)
        found = self._find(caller, request_id)
        printing.mark(
            self._session,
            found,
            printer_id,
            expected=seen,
            job_count=job_count,
            user=user,
            now=self._parts.clock.now(),
        )
        return self._saved(caller, found)

    def set_job_count(
        self, caller: Principal, request_id: int, *, seen: RequestStatus, job_count: int
    ) -> RequestDetail:
        """Change how many finished print jobs the current attempt needs. At or below the
        jobs already finished, the request moves to Done, which notifies."""
        user = self.check(caller, Gate.PRINTING)
        found = self._find(caller, request_id)
        moved = printing.set_job_count(
            self._session,
            found,
            expected=seen,
            job_count=job_count,
            user=user,
            now=self._parts.clock.now(),
        )
        return self._saved(caller, found, self._notify_moved(moved))
