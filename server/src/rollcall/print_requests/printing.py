"""Next to print, job counts and progress (#353), as the MCP endpoint's request views read them.

Marking a request and setting its job count are the Rust front door's
(`server-rs/src/print_requests/printing.rs`), and so are the moves that a printer's print jobs
make (`server-rs/src/print_requests/from_printers.rs`).

**Next to print**: an Editor or Admin marks a request on a printer, while it is Queued, or
Waiting on Filament with a print job in its current attempt.

**Job count**: how many finished print jobs the current attempt needs before the request is
Done. It can be changed while the request is Waiting on Filament, Queued or Printing.
"""

from dataclasses import dataclass

from rollcall.db.print_job_models import PrintJob
from rollcall.db.request_models import PrintRequest
from rollcall.domain.enums import PrintJobResult, RequestStatus
from rollcall.print_requests import pipeline

S = RequestStatus
# Where the job count can be changed.
COUNTABLE = (S.WAITING_ON_FILAMENT, S.QUEUED, S.PRINTING)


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
