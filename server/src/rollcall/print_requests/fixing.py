"""Fixing print jobs after the fact (#355): what the printer link got wrong or couldn't know.

- **Linking afterwards**: a job that belongs to no request is linked to a Queued or Waiting
  on Filament request, in its current attempt, and counts as if it had been linked live: a
  running job moves the request to Printing; a finished one takes its share off the holds
  and may move it to Done; a failed one leaves the holds.
- **Unlinking**: while the request is Queued, Waiting on Filament or Printing, a job of its
  current attempt is unlinked, and what its finish took off the holds is put back.
- **Correcting a result**: a job that has ended is marked finished or failed, settling one
  whose end wasn't seen. A job of a request's current attempt recounts the request: a finish
  takes its share, and a finish taken away puts it back.
- **Usage** (#356): each of these works the job's estimate out again from its link and
  result (`usage`): a job linked afterwards gets one, an unlinked job loses it, and a job
  corrected to failed has it scaled by its progress.

Once the request is Done, Picked Up, Failed or Cancelled (or the job is of an earlier
attempt), unlinking and correcting are refused: RollCall never reopens a closed request.
Each change writes request history with who made it, and the request then moves where its
jobs put it (`printing.settle`), automatically: to Done once its finished jobs reach the job
count, to Printing while one runs, else to Queued or Waiting on Filament by its holds.
"""

from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.db.print_job_models import PrintJob
from rollcall.db.request_models import PrintRequest, RequestHistory, RequestPrintJob
from rollcall.domain.enums import HistoryKind, PrintJobResult, RequestStatus
from rollcall.print_requests import pipeline, printing, shares, usage
from rollcall.print_requests.pipeline import Moved
from rollcall.print_requests.refused import Refused
from rollcall.services import print_jobs

S = RequestStatus

# Where a job can be linked to a request afterwards.
LINKABLE = (S.QUEUED, S.WAITING_ON_FILAMENT)
# Where a request's jobs can be unlinked or corrected: it is still open.
OPEN = (S.QUEUED, S.WAITING_ON_FILAMENT, S.PRINTING)
# The results a person may give a job.
RESULTS = (PrintJobResult.FINISHED, PrintJobResult.FAILED)

RESULT = "result"
NO_SUCH_JOB = "no such print job"
NOT_LINKABLE = "A print job can be linked only to a Queued request, or one waiting on filament."
ALREADY_LINKED = "This print job already belongs to a request. Reload to see it."
CLOSED = "This request is closed, so its print jobs can't be changed."
EARLIER_ATTEMPT = "This print job belongs to an earlier attempt, so it can't be changed."
STILL_RUNNING = "This print job is still running."
NOT_A_RESULT = "Choose finished or failed."


def _job(session: Session, job_id: int) -> PrintJob:
    found = session.get(PrintJob, job_id)
    if found is None:
        raise Refused.not_found(NO_SUCH_JOB)
    return found


def _link_of(session: Session, job: PrintJob) -> RequestPrintJob | None:
    return session.scalar(select(RequestPrintJob).where(RequestPrintJob.print_job_id == job.id))


def _history(
    request: PrintRequest,
    kind: HistoryKind,
    job: PrintJob,
    user: User,
    now: datetime,
    **values: str,
) -> None:
    request.history.append(
        RequestHistory(kind=kind, user=user, at=now, printer_name=job.printer_name, **values)
    )
    request.updated_at = now


def _open(request: PrintRequest, link: RequestPrintJob) -> None:
    """Refuse a change to a job of a closed request, or of an earlier attempt."""
    if request.status not in OPEN:
        raise Refused.forbidden(CLOSED)
    if link.attempt != pipeline.attempt(request):
        raise Refused.forbidden(EARLIER_ATTEMPT)


def link(
    session: Session,
    request: PrintRequest,
    job_id: int,
    *,
    expected: RequestStatus,
    user: User,
    now: datetime,
) -> Moved | None:
    """Link a job that belongs to no request to the request's current attempt, and count
    it; the move that follows, when it notifies."""
    if request.status != expected:
        raise Refused.stale(pipeline.STALE)
    if request.status not in LINKABLE:
        raise Refused.forbidden(NOT_LINKABLE)
    job = _job(session, job_id)
    if _link_of(session, job) is not None:
        raise Refused.stale(ALREADY_LINKED)
    linked = RequestPrintJob(job=job, attempt=pipeline.attempt(request))
    request.print_jobs.append(linked)
    _history(request, HistoryKind.JOB_LINKED, job, user, now, to_value=str(job.id))
    session.flush()
    usage.estimate(session, job)
    if job.result is PrintJobResult.FINISHED:
        printing.take_share(session, linked)
    return printing.settle(session, request, now)


def unlink(
    session: Session,
    request: PrintRequest,
    job_id: int,
    *,
    expected: RequestStatus,
    user: User,
    now: datetime,
) -> None:
    """Unlink one of the request's jobs, put back what its finish took off the holds, and
    recount the request."""
    if request.status != expected:
        raise Refused.stale(pipeline.STALE)
    job = _job(session, job_id)
    found = _link_of(session, job)
    if found is None or found.request_id != request.id:
        raise Refused.not_found(NO_SUCH_JOB)
    _open(request, found)
    shares.put_back(session, found)
    request.print_jobs.remove(found)
    session.delete(found)
    _history(request, HistoryKind.JOB_UNLINKED, job, user, now, to_value=str(job.id))
    session.flush()
    usage.estimate(session, job)
    printing.settle(session, request, now)


def correct(
    session: Session, job_id: int, result: PrintJobResult, *, user: User, now: datetime
) -> Moved | None:
    """Give a job that has ended a person's result, and recount its request, if any; the
    move that follows, when it notifies (Done)."""
    if result not in RESULTS:
        raise Refused.invalid({RESULT: NOT_A_RESULT})
    job = _job(session, job_id)
    if job.ended_at is None:
        raise Refused.forbidden(STILL_RUNNING)
    found = _link_of(session, job)
    if found is not None:
        _open(found.request, found)
    before = job.result
    if before is result:
        return None
    print_jobs.correct_result(job, result)
    session.flush()
    if found is None:
        return None
    request = found.request
    _history(
        request,
        HistoryKind.RESULT_CORRECTED,
        job,
        user,
        now,
        from_value=before.value if before else "",
        to_value=result.value,
    )
    session.flush()
    # Before the holds shrink or grow back: the estimate is their share.
    usage.estimate(session, job)
    if before is PrintJobResult.FINISHED:
        shares.put_back(session, found)
    elif result is PrintJobResult.FINISHED:
        printing.take_share(session, found)
    return printing.settle(session, request, now)
