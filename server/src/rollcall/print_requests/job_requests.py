"""Print Requests' answer to the Printer page's questions: each printer's Next to print
request, and the request a print job belongs to.

Wired in at start as the app's `JobRequestReader` (`api/print_job_requests.py`), so Inventory
reads it without importing Print Requests (ADR-0014, ADR-0020). The Printer page is for
Editors and Admins only, who see every request. Home Assistant's request sensors read the
request a printer's running job belongs to through it too (#357).
"""

from collections.abc import Collection

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.api.print_job_requests import JobRequest
from rollcall.db.request_models import NextToPrint, PrintRequest, RequestPrintJob
from rollcall.print_requests import printing


def _request(request: PrintRequest) -> JobRequest:
    progress = printing.progress(request)
    return JobRequest(
        id=request.id,
        title=request.title,
        finished=progress.finished if progress else None,
        failed=progress.failed if progress else None,
        job_count=progress.job_count if progress else None,
        requester=request.requester.username,
        priority=request.priority,
        status=request.status,
    )


class JobRequests:
    def next_to_print(
        self, session: Session, printer_ids: Collection[int]
    ) -> dict[int, JobRequest]:
        marks = session.scalars(select(NextToPrint).where(NextToPrint.printer_id.in_(printer_ids)))
        return {mark.printer_id: _request(mark.request) for mark in marks}

    def linked(self, session: Session, job_ids: Collection[int]) -> dict[int, JobRequest]:
        links = session.scalars(
            select(RequestPrintJob).where(RequestPrintJob.print_job_id.in_(job_ids))
        )
        return {link.print_job_id: _request(link.request) for link in links}


JOB_REQUESTS = JobRequests()
