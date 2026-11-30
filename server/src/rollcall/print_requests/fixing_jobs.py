"""Fixing print jobs after the fact (#355): linking a job to a request afterwards, unlinking
it, and correcting a job's result (`fixing`).

For signed-in Editors and Admins only; tokens are refused, since each change records who
made it. Linking and unlinking name the status the caller saw the request in, and are
refused STALE when it has moved on (or the job was linked meanwhile), FORBIDDEN when the
request's status doesn't allow it, and NOT_FOUND for a job that isn't there (or isn't the
request's). A correction is refused FORBIDDEN for a job still running or of a closed
request, and INVALID for a result other than finished or failed. Nothing is saved when it is
refused. A move to Done that follows, or the first to Printing in an attempt, notifies the
requester once the change has committed.
"""

from rollcall.auth import Principal
from rollcall.domain.enums import PrintJobResult, RequestStatus
from rollcall.print_requests import fixing
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.views import RequestDetail


class FixingJobs(Core):
    def link_print_job(
        self, caller: Principal, request_id: int, job_id: int, *, seen: RequestStatus
    ) -> RequestDetail:
        """Link a print job that belongs to no request to this one, counting it as if it
        had been linked live."""
        user = self.check(caller, Gate.PRINTING)
        found = self._find(caller, request_id)
        moved = fixing.link(
            self._session, found, job_id, expected=seen, user=user, now=self._parts.clock.now()
        )
        return self._saved(caller, found, self._notify_moved(moved))

    def unlink_print_job(
        self, caller: Principal, request_id: int, job_id: int, *, seen: RequestStatus
    ) -> RequestDetail:
        """Unlink one of the request's print jobs, putting back its hold share."""
        user = self.check(caller, Gate.PRINTING)
        found = self._find(caller, request_id)
        fixing.unlink(
            self._session, found, job_id, expected=seen, user=user, now=self._parts.clock.now()
        )
        return self._saved(caller, found)

    def correct_print_job(self, caller: Principal, job_id: int, result: PrintJobResult) -> None:
        """Correct a print job's result, or settle one whose end wasn't seen, recounting its
        request if it has one."""
        user = self.check(caller, Gate.PRINTING)
        moved = fixing.correct(
            self._session, job_id, result, user=user, now=self._parts.clock.now()
        )
        self._session.commit()
        self._notify_moved(moved)()
