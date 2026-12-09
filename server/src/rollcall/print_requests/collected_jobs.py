"""Print jobs put in a collection directly (#419): a print job that no request asked for,
such as a test print, grouped with the work it belongs to. Who may do it is checked by
`Collecting`; these check the print job.

- only a print job that has ended (finished or failed) is put in, refused FORBIDDEN while it
  runs, so its use is known
- a print job linked to a request is refused FORBIDDEN: a request's print jobs are in their
  request's collection
- a print job is in at most one collection: putting it in another moves it there
- putting it in clears its person set by hand (#378), since it is then the collection
  owner's use
- linking it to a request afterwards (#355) takes it out (`fixing.link`)
"""

from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.db.print_job_models import PrintJob
from rollcall.db.request_models import Collection, CollectionPrintJob, RequestPrintJob
from rollcall.print_requests.job_lookup import NO_SUCH_JOB, job_or_not_found
from rollcall.print_requests.refused import Refused
from rollcall.services.print_jobs import set_person

STILL_RUNNING = "This print job is still running. Put it in a collection once it has ended."
LINKED = (
    "This print job belongs to a request, so it is in its request's collection, not one of its own."
)


def link_of(session: Session, job: PrintJob) -> CollectionPrintJob | None:
    """The job's link to the collection it was put in, if it is in one."""
    return session.scalar(
        select(CollectionPrintJob).where(CollectionPrintJob.print_job_id == job.id)
    )


def put_in(
    session: Session, collection: Collection, job_id: int, *, by: User, now: datetime
) -> None:
    """Put the print job in the collection, moving it from any other."""
    job = job_or_not_found(session, job_id)
    if job.ended_at is None:
        raise Refused.forbidden(STILL_RUNNING)
    if session.scalar(select(RequestPrintJob.id).where(RequestPrintJob.print_job_id == job.id)):
        raise Refused.forbidden(LINKED)
    found = link_of(session, job)
    if found is None:
        collection.print_jobs.append(CollectionPrintJob(job=job, put_in_at=now))
    elif found.collection_id != collection.id:
        found.collection = collection
        found.put_in_at = now
    if job.person_id is not None:
        set_person(job, None, by, now)


def take_out(session: Session, collection: Collection, job_id: int) -> None:
    """Take the print job out of the collection; NOT_FOUND when it isn't in it."""
    job = job_or_not_found(session, job_id)
    found = link_of(session, job)
    if found is None or found.collection_id != collection.id:
        raise Refused.not_found(NO_SUCH_JOB)
    collection.print_jobs.remove(found)


def take_out_of_any(session: Session, job: PrintJob) -> None:
    """Take the print job out of the collection it was put in, if any."""
    found = link_of(session, job)
    if found is not None:
        found.collection.print_jobs.remove(found)
