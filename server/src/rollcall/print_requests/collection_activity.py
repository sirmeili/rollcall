"""A collection's last activity, worked out live, never stored (#414): the latest of when it
was created and renamed, when a print job was put in it directly (or moved there), and the
end of any print job put in it (#419). Putting requests in, and the end of their print jobs,
join this as they are built; a request's status changes never count."""

from datetime import datetime

from sqlalchemy import func, select
from sqlalchemy.orm import Session

from rollcall.db.print_job_models import PrintJob
from rollcall.db.request_models import Collection, CollectionPrintJob


def _print_jobs(session: Session, ids: list[int]) -> dict[int, datetime]:
    """The latest put-in time or end of the print jobs put in each collection directly."""
    rows = session.execute(
        select(
            CollectionPrintJob.collection_id,
            func.max(CollectionPrintJob.put_in_at),
            func.max(PrintJob.ended_at),
        )
        .join(PrintJob, PrintJob.id == CollectionPrintJob.print_job_id)
        .where(CollectionPrintJob.collection_id.in_(ids))
        .group_by(CollectionPrintJob.collection_id)
    )
    return {
        collection_id: max(at for at in (put_in, ended) if at is not None)
        for collection_id, put_in, ended in rows
    }


def last_activity(session: Session, collections: list[Collection]) -> dict[int, datetime]:
    """Each collection's last activity, by its id."""
    jobs = _print_jobs(session, [c.id for c in collections])
    return {
        c.id: max(at for at in (c.created_at, c.renamed_at, jobs.get(c.id)) if at is not None)
        for c in collections
    }
