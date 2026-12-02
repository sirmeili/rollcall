"""Record each print job a printer runs, from what its reports show (#352).

- A job is recorded from the first report showing it running (preparing, printing or
  paused) with a task ID, and ended on the first report showing it finished or failed.
- A changed task ID tells a new job from the same one reported again. Bambu keeps
  reporting a finished job's state until the next one starts, so a job that ended while the
  link was down is closed on reconnect, at that time; a job only ever seen ended is not one
  RollCall saw running, and is not recorded.
- A job replaced by another without an end is ended as end not seen.
- Each AMS slot `tray_now` points at while the job runs is added to its slots, with the
  spool loaded there then. Pausing changes nothing here: it is only the live state.
- What the job used on each of those spools is worked out when it ends (`job_usage`), with
  the progress it last reported while running.

The open job is read from the database, not kept on the link, so a restart picks it up.
Callers own the transaction: this flushes but does not commit. Each job that starts or ends
is noted on the session (`stock_changes.print_job_changed`), so anything outside Inventory
may react before the commit (ADR-0020).
"""

from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session, selectinload

from rollcall.db.models import Printer, Spool, User
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import PrintJobResult
from rollcall.printer.job_report import AmsSlot, JobReport
from rollcall.services import job_usage, stock_changes

RECENT_LIMIT = 50


def track(session: Session, printer: Printer, report: JobReport, now: datetime) -> None:
    """Bring the printer's print jobs up to date with its job as last reported."""
    job = open_job(session, printer.id)
    replaced = report.task_id is not None and (report.running or report.ended)
    if job is not None and replaced and report.task_id != job.task_id:
        _end(session, printer, job, PrintJobResult.END_NOT_SEEN, None, now)
        job = None
    if report.running and report.task_id:
        if job is None:
            job = PrintJob(
                printer_id=printer.id,
                printer_name=printer.name,
                task_id=report.task_id,
                started_at=now,
            )
            session.add(job)
            session.flush()
            stock_changes.print_job_changed(session, job.id)
        if report.name:
            job.name = report.name
        if report.slot is not None:
            _use_slot(job, printer, report.slot)
    elif job is not None and report.ended:
        finished = report.state == "finished"
        result = PrintJobResult.FINISHED if finished else PrintJobResult.FAILED
        _end(session, printer, job, result, report.progress, now)
    session.flush()


def open_job(session: Session, printer_id: int) -> PrintJob | None:
    """The printer's job that has started and not ended, if any."""
    return session.scalar(
        select(PrintJob)
        .where(PrintJob.printer_id == printer_id, PrintJob.ended_at.is_(None))
        .order_by(PrintJob.started_at.desc(), PrintJob.id.desc())
        .limit(1)
    )


def recorded_job(session: Session, printer_id: int, report: JobReport | None) -> int | None:
    """The recorded print job a live report is of: the printer's latest with its task. None
    with no report, or before the job is recorded."""
    if report is None or report.task_id is None:
        return None
    return session.scalar(
        select(PrintJob.id)
        .where(PrintJob.printer_id == printer_id, PrintJob.task_id == report.task_id)
        .order_by(PrintJob.started_at.desc(), PrintJob.id.desc())
        .limit(1)
    )


def recent_jobs(
    session: Session, *, printer_id: int | None = None, limit: int = RECENT_LIMIT
) -> list[PrintJob]:
    """Print jobs, newest first, with their slots and those slots' spools, and their
    person and who set it."""
    query = (
        select(PrintJob)
        .options(
            selectinload(PrintJob.slots)
            .selectinload(PrintJobSlot.spool)
            .selectinload(Spool.product),
            selectinload(PrintJob.person),
            selectinload(PrintJob.person_by),
        )
        .order_by(PrintJob.started_at.desc(), PrintJob.id.desc())
        .limit(limit)
    )
    if printer_id is not None:
        query = query.where(PrintJob.printer_id == printer_id)
    return list(session.scalars(query))


def correct_result(job: PrintJob, result: PrintJobResult) -> None:
    """A person's result for a job that has ended: finished or failed, kept as corrected.
    The caller checks the job has ended and recounts anything that follows from it."""
    job.result = result
    job.result_corrected = True


def set_person(job: PrintJob, person: User | None, by: User, now: datetime) -> None:
    """Set whose use a job linked to no request is, or clear it (None), recording who did
    and when (#378). The caller checks the job isn't linked: a linked job is always its
    requester's."""
    job.person = person
    job.person_by = by
    job.person_at = now


def _end(
    session: Session,
    printer: Printer,
    job: PrintJob,
    result: PrintJobResult,
    progress: int | None,
    now: datetime,
) -> None:
    job.ended_at = now
    job.result = result
    job.progress_pct = progress
    session.flush()
    job_usage.measure(session, job, printer)
    stock_changes.print_job_changed(session, job.id)


def _use_slot(job: PrintJob, printer: Printer, slot: AmsSlot) -> None:
    if any((s.ams_index, s.tray_index) == slot for s in job.slots):
        return
    loaded = next(
        (s for s in printer.slots if (s.ams_index, s.tray_index) == slot),
        None,
    )
    used = PrintJobSlot(
        ams_index=slot.ams_index,
        tray_index=slot.tray_index,
        spool_id=loaded.spool_id if loaded else None,
    )
    job_usage.start(printer, used)
    job.slots.append(used)
