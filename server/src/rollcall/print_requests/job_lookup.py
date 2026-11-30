"""Finding the print job a fix names (#355, #356): refused NOT_FOUND when it isn't there,
and FORBIDDEN while it runs, for the fixes that need it ended."""

from sqlalchemy.orm import Session

from rollcall.db.print_job_models import PrintJob
from rollcall.print_requests.refused import Refused

NO_SUCH_JOB = "no such print job"
STILL_RUNNING = "This print job is still running. Fix it once it has ended."


def job_or_not_found(session: Session, job_id: int) -> PrintJob:
    found = session.get(PrintJob, job_id)
    if found is None:
        raise Refused.not_found(NO_SUCH_JOB)
    return found


def refuse_running(job: PrintJob) -> None:
    if job.ended_at is None:
        raise Refused.forbidden(STILL_RUNNING)
