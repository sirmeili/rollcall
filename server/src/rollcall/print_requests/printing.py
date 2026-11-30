"""Next to print, job counts, and the moves a printer's print jobs make (#353).

**Next to print**: an Editor or Admin marks a request on a printer, while it is Queued, or
Waiting on Filament with a print job in its current attempt. A printer has at most one mark,
and a new one replaces it (the old request's history says so); a request may be marked on
several printers. Marking sets the job count, 1 unless given. The marks are cleared when the
request is Done, Failed or Cancelled (`pipeline.record`), and when the printer is removed.

**Job count**: how many finished print jobs the current attempt needs before the request is
Done. It can be changed while the request is Waiting on Filament, Queued or Printing.
Lowering it to the jobs already finished, or below, makes it the jobs finished and moves the
request to Done (#355); the web app asks first. Reprint sets it back to 1.

**The printer's moves** come from Inventory's print jobs, through the stock-change hook, in
the link's own transaction (ADR-0020): a job that starts on a marked printer belongs to that
request, in its current attempt, and moves it to Printing from Queued or Waiting on Filament.
When a job of a Printing request ends, the request moves to Done once its finished jobs reach
the job count; otherwise it stays Printing while another of its jobs runs, or goes back to
Queued, still marked, so the retry links on its own. A failed job never fails the request.

Every mark, count change and automatic move writes request history; automatic ones name the
printer, unless they follow a person's fix (`fixing`, #355), whose own entry names them.

**Holds** (#354): marking and setting the job count set each hold's share over the jobs
still to print (`shares`). Each finished job takes its share off each hold, and a request
going back between jobs lands on Queued when its grams still to print are covered (holding more
for any short), otherwise on Waiting on Filament. A failed job, or one whose end wasn't seen,
leaves the holds as they are.

**Usage** (#356): when a linked job ends, its estimate on each spool it used is set from
the holds' shares (`usage`), before they shrink.
"""

from dataclasses import dataclass
from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Printer, User
from rollcall.db.print_job_models import PrintJob
from rollcall.db.request_models import (
    NextToPrint,
    PrintRequest,
    RequestHistory,
    RequestPrintJob,
)
from rollcall.domain.enums import HistoryKind, PrintJobResult, RequestStatus
from rollcall.print_requests import filament, filament_retry, pipeline, shares, usage
from rollcall.print_requests.pipeline import Moved, Mover
from rollcall.print_requests.refused import Refused
from rollcall.services.made_by import MadeBy

JOB_COUNT_MIN = 1
JOB_COUNT_MAX = 1000
JOB_COUNT = "job_count"
PRINTER = "printer_id"

NOT_MARKABLE = (
    "Only a Queued request, or one waiting on filament after a print job, can be marked "
    "next to print."
)
NOT_COUNTABLE = "The job count can be changed only while a request is being printed."
NO_SUCH_PRINTER = "Choose a printer."
COUNT_RANGE = f"The job count must be {JOB_COUNT_MIN} to {JOB_COUNT_MAX:,}."

S = RequestStatus
# Where the job count can be changed.
COUNTABLE = (S.WAITING_ON_FILAMENT, S.QUEUED, S.PRINTING)
# Where a job's start moves its request to Printing.
STARTS = (S.QUEUED, S.WAITING_ON_FILAMENT)


@dataclass(frozen=True)
class Progress:
    """The current attempt's print jobs: "k of N printed · j failed"."""

    finished: int
    failed: int
    job_count: int


def attempt_jobs(request: PrintRequest, attempt: int) -> list[PrintJob]:
    """The attempt's print jobs, oldest first."""
    return [link.job for link in request.print_jobs if link.attempt == attempt]


def current_jobs(request: PrintRequest) -> list[PrintJob]:
    return attempt_jobs(request, pipeline.attempt(request))


def _finished(jobs: list[PrintJob]) -> int:
    return sum(1 for job in jobs if job.result is PrintJobResult.FINISHED)


def progress(request: PrintRequest) -> Progress | None:
    """The current attempt's progress, while it has a print job; else None."""
    jobs = current_jobs(request)
    if not jobs:
        return None
    failed = sum(1 for job in jobs if job.result is PrintJobResult.FAILED)
    return Progress(finished=_finished(jobs), failed=failed, job_count=request.job_count)


def markable(request: PrintRequest) -> bool:
    """Queued, or Waiting on Filament with a print job in its current attempt."""
    if request.status is S.QUEUED:
        return True
    return request.status is S.WAITING_ON_FILAMENT and bool(current_jobs(request))


def countable(request: PrintRequest) -> bool:
    return request.status in COUNTABLE


def _in_range(job_count: int) -> None:
    if not JOB_COUNT_MIN <= job_count <= JOB_COUNT_MAX:
        raise Refused.invalid({JOB_COUNT: COUNT_RANGE})


def _checked_count(request: PrintRequest, job_count: int) -> int:
    """The jobs still to print at this job count; refused when out of range or not above
    the jobs already finished."""
    _in_range(job_count)
    finished = _finished(current_jobs(request))
    if job_count <= finished:
        raise Refused.invalid({JOB_COUNT: f"Give more than the {finished} already printed."})
    return job_count - finished


def _history(
    request: PrintRequest, kind: HistoryKind, user: User | None, now: datetime, **values: str
) -> None:
    request.history.append(RequestHistory(kind=kind, user=user, at=now, **values))
    request.updated_at = now


def _count(request: PrintRequest, job_count: int, user: User, now: datetime) -> None:
    if job_count == request.job_count:
        return
    _history(
        request,
        HistoryKind.JOB_COUNT_CHANGED,
        user,
        now,
        from_value=str(request.job_count),
        to_value=str(job_count),
    )
    request.job_count = job_count


def _stale(request: PrintRequest, expected: RequestStatus) -> None:
    if request.status != expected:
        raise Refused.stale(pipeline.STALE)


def mark(
    session: Session,
    request: PrintRequest,
    printer_id: int,
    *,
    expected: RequestStatus,
    job_count: int | None,
    user: User,
    now: datetime,
) -> None:
    """Mark the request Next to print on the printer, replacing that printer's mark, and
    set its job count (1 unless given)."""
    _stale(request, expected)
    if not markable(request):
        raise Refused.forbidden(NOT_MARKABLE)
    printer = session.get(Printer, printer_id)
    if printer is None:
        raise Refused.invalid({PRINTER: NO_SUCH_PRINTER})
    count = 1 if job_count is None else job_count
    jobs_left = _checked_count(request, count)
    existing = session.scalar(select(NextToPrint).where(NextToPrint.printer_id == printer_id))
    if existing is None or existing.request_id != request.id:
        if existing is not None:
            replaced = existing.request
            replaced.marks.remove(existing)
            _history(replaced, HistoryKind.UNMARKED, user, now, to_value=printer.name)
            # Free the printer's one mark before the new one is written.
            session.flush()
        request.marks.append(NextToPrint(printer=printer, printer_name=printer.name, marked_at=now))
        _history(request, HistoryKind.NEXT_TO_PRINT, user, now, to_value=printer.name)
    _count(request, count, user, now)
    shares.set_shares(session, request, jobs_left)


def set_job_count(
    session: Session,
    request: PrintRequest,
    *,
    expected: RequestStatus,
    job_count: int,
    user: User,
    now: datetime,
) -> Moved | None:
    """Change the current attempt's job count, and set the holds' shares again over the
    jobs still to print. At or below the jobs already finished (the web app asks first),
    the count becomes the jobs finished and the request moves to Done, releasing what's
    left of its holds (#355); that move, which notifies."""
    _stale(request, expected)
    if not countable(request):
        raise Refused.forbidden(NOT_COUNTABLE)
    _in_range(job_count)
    finished = _finished(current_jobs(request))
    if finished and job_count <= finished:
        _count(request, finished, user, now)
        return _move(session, request, S.DONE, now, None)
    jobs_left = _checked_count(request, job_count)
    _count(request, job_count, user, now)
    shares.set_shares(session, request, jobs_left)
    return None


# The printer's moves


def _printed_before(request: PrintRequest) -> bool:
    """Whether the request has been Printing already in its current attempt."""
    printing = False
    for entry in request.history:
        if entry.kind is not HistoryKind.STATUS_CHANGED:
            continue
        if (entry.from_value, entry.to_value) in pipeline.REPRINTS:
            printing = False
        elif entry.to_value == S.PRINTING.value:
            printing = True
    return printing


def _move(
    session: Session,
    request: PrintRequest,
    to_status: RequestStatus,
    now: datetime,
    printer_name: str | None,
) -> Moved:
    """An automatic move, by the printer whose job made it, or None for one that follows
    a person's fix (#355), whose own entry names them."""
    return filament.make_move(
        session,
        request,
        expected=request.status,
        to_status=to_status,
        grams={},
        movers={Mover.AUTOMATIC},
        by=MadeBy(),
        note="",
        now=now,
        printer_name=printer_name,
    )


def settle(
    session: Session, request: PrintRequest, now: datetime, printer_name: str | None = None
) -> Moved | None:
    """Move an open request to where its current attempt's print jobs put it: Done once its
    finished jobs reach the job count; Printing while one runs; otherwise, between jobs,
    Queued or Waiting on Filament by its remaining holds. The move, when it notifies (Done,
    or the first to Printing in the attempt)."""
    jobs = current_jobs(request)
    if _finished(jobs) >= request.job_count:
        return _move(session, request, S.DONE, now, printer_name)
    if any(job.ended_at is None for job in jobs):
        if request.status not in STARTS:
            return None
        first = not _printed_before(request)
        moved = _move(session, request, S.PRINTING, now, printer_name)
        return moved if first else None
    landing = filament_retry.between_jobs(session, request, now)
    if landing is not request.status:
        _move(session, request, landing, now, printer_name)
    return None


def _started(session: Session, job: PrintJob, now: datetime) -> Moved | None:
    """Link a job that started on a marked printer to its request, and move it to
    Printing; the move, when it notifies (the first to Printing in the attempt)."""
    if job.printer_id is None:
        return None
    marked = session.scalar(select(NextToPrint).where(NextToPrint.printer_id == job.printer_id))
    if marked is None:
        return None
    request = marked.request
    request.print_jobs.append(RequestPrintJob(job=job, attempt=pipeline.attempt(request)))
    if request.status not in STARTS:
        return None
    first = not _printed_before(request)
    moved = _move(session, request, S.PRINTING, now, job.printer_name)
    return moved if first else None


def _ended(session: Session, link: RequestPrintJob, now: datetime) -> Moved | None:
    """Move a Printing request on after one of its jobs ended; the move, when it notifies
    (Done)."""
    request = link.request
    if request.status is not S.PRINTING or link.attempt != pipeline.attempt(request):
        return None
    if link.job.result is PrintJobResult.FINISHED:
        take_share(session, link)
    return settle(session, request, now, link.job.printer_name)


def take_share(session: Session, link: RequestPrintJob) -> None:
    """Take a finished job's share off its request's holds, over the jobs that were still
    to print before it."""
    request = link.request
    finished = _finished(current_jobs(request))
    shares.take(session, link, jobs_left=request.job_count - finished + 1)


def print_jobs_changed(session: Session, job_ids: list[int], now: datetime) -> list[Moved]:
    """React to print jobs that started or ended, in order; the moves that notify the
    requester."""
    notify: list[Moved] = []
    for job_id in job_ids:
        job = session.get(PrintJob, job_id)
        if job is None:
            continue
        link = session.scalar(select(RequestPrintJob).where(RequestPrintJob.print_job_id == job_id))
        if link is None and job.ended_at is None:
            moved = _started(session, job, now)
        elif link is not None and job.ended_at is not None:
            # Before the holds shrink and Done releases them: the estimate is their share.
            usage.estimate(session, job)
            moved = _ended(session, link, now)
        else:
            moved = None
        if moved is not None:
            notify.append(moved)
        session.flush()
    return notify
