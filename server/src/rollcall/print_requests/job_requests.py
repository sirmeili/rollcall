"""Print Requests' answer to the Printer page's questions: each printer's Next to print
request, the request a print job belongs to, and the collection one was put in directly
(#419); and to stats' (#383): whose use each print job is.

Wired in at start as the app's `JobRequestReader` (`services/job_requests.py`), so Inventory
reads it without importing Print Requests (ADR-0014, ADR-0020). The Printer page is for
Editors and Admins only, who see every request. Home Assistant's request sensors read the
request a printer's running job belongs to through it too (#357).
"""

from collections.abc import Collection

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.request_models import Collection as GroupOfWork
from rollcall.db.request_models import (
    CollectionPrintJob,
    NextToPrint,
    PrintRequest,
    RequestPrintJob,
)
from rollcall.print_requests import printing
from rollcall.services.job_requests import JobCollection, JobRequest, RequestProgress


def _request(request: PrintRequest) -> JobRequest:
    progress = printing.progress(request)
    return JobRequest(
        id=request.id,
        title=request.title,
        progress=RequestProgress(progress.finished, progress.failed, progress.job_count)
        if progress
        else None,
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

    def collected(self, session: Session, job_ids: Collection[int]) -> dict[int, JobCollection]:
        links = session.scalars(
            select(CollectionPrintJob).where(CollectionPrintJob.print_job_id.in_(job_ids))
        )
        return {
            link.print_job_id: JobCollection(
                link.collection.id,
                link.collection.name,
                link.collection.owner.username if link.collection.owner else None,
            )
            for link in links
        }


JOB_REQUESTS = JobRequests()


def requesters(session: Session, job_ids: Collection[int]) -> dict[int, int | None]:
    """The app's `JobRequesters`: each linked job's requester's user ID, and each job put in
    a collection directly its owner's (None: it has none), by job ID."""
    owners = session.execute(
        select(CollectionPrintJob.print_job_id, GroupOfWork.owner_id)
        .join(CollectionPrintJob.collection)
        .where(CollectionPrintJob.print_job_id.in_(job_ids))
    )
    rows = session.execute(
        select(RequestPrintJob.print_job_id, PrintRequest.requester_id)
        .join(RequestPrintJob.request)
        .where(RequestPrintJob.print_job_id.in_(job_ids))
    )
    return {job_id: user_id for job_id, user_id in [*owners, *rows]}
