"""Correcting what a print job used on a spool, by hand (#356).

For signed-in Editors and Admins only; tokens are refused, since the figure records who set
it. Any ended print job can be corrected, linked to a request or not. It is refused NOT_FOUND
for a job that doesn't exist or a spool it didn't use, FORBIDDEN while the job runs, and
INVALID for grams out of range. The hand figure replaces the AMS figure and the estimate; on
a spool the AMS doesn't measure, grams left change by the difference (`job_usage`).
"""

from rollcall.auth import Principal
from rollcall.db.print_job_models import PrintJob
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.refused import Refused
from rollcall.print_requests.usage_views import SpoolUsage, usage_of
from rollcall.services import job_usage

GRAMS = "grams"
NO_SUCH_JOB = "no such print job"
NOT_USED = "the print job didn't use that spool"
STILL_RUNNING = "A print job's grams can be corrected once it has ended."
GRAMS_RANGE = f"Give 0 to {job_usage.MAX_GRAMS:,} g."


class CorrectingUsage(Core):
    def correct_usage(
        self, caller: Principal, job_id: int, spool_id: int, grams: int
    ) -> list[SpoolUsage]:
        """Set the grams the print job used on the spool; the job's usage, every spool's."""
        user = self.check(caller, Gate.PRINTING)
        job = self._session.get(PrintJob, job_id)
        if job is None:
            raise Refused.not_found(NO_SUCH_JOB)
        slot = next((s for s in job.slots if s.spool_id == spool_id), None)
        if slot is None:
            raise Refused.not_found(NOT_USED)
        if job.ended_at is None:
            raise Refused.forbidden(STILL_RUNNING)
        if not 0 <= grams <= job_usage.MAX_GRAMS:
            raise Refused.invalid({GRAMS: GRAMS_RANGE})
        job_usage.correct(self._session, slot, grams, user, self._parts.clock.now())
        self._session.commit()
        self._session.refresh(job)
        return usage_of(job)
