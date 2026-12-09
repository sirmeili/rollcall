"""The print requests the Printer page and Home Assistant name: each printer's Next to print
request, the request a print job belongs to, and the collection a print job was put in
directly (#419); and, for each person's use in stats (#383), whose use each print job is.

Print jobs name no request, and Inventory never imports Print Requests (ADR-0014). So the
app wires in a `JobRequestReader` and a `JobRequesters` at start
(`print_requests/job_requests.py`) that answer them (ADR-0020).
"""

from collections.abc import Collection
from dataclasses import dataclass
from typing import Protocol

from sqlalchemy.orm import Session

from rollcall.domain.enums import Priority, RequestStatus


@dataclass(frozen=True)
class RequestProgress:
    """A request's current attempt's print jobs: "finished of job_count printed"."""

    finished: int
    failed: int
    job_count: int


@dataclass(frozen=True)
class JobRequest:
    id: int
    title: str
    # None until the current attempt has a print job.
    progress: RequestProgress | None
    # For Home Assistant's request sensor (#357): the requester's username, the name users
    # go by, and the request's priority.
    requester: str
    priority: Priority
    # For unlinking from the Printer page, which names the status it saw (#355).
    status: RequestStatus


@dataclass(frozen=True)
class JobCollection:
    """The collection a print job was put in directly (#419)."""

    id: int
    name: str
    # The owner's username, whose use the job is; None once their account is deleted.
    owner: str | None


class JobRequestReader(Protocol):
    def next_to_print(
        self, session: Session, printer_ids: Collection[int]
    ) -> dict[int, JobRequest]:
        """Each printer's Next to print request, by printer ID; printers with none are left
        out."""
        ...

    def linked(self, session: Session, job_ids: Collection[int]) -> dict[int, JobRequest]:
        """The request each print job belongs to, by job ID; jobs with none are left out."""
        ...

    def collected(self, session: Session, job_ids: Collection[int]) -> dict[int, JobCollection]:
        """The collection each print job was put in directly, by job ID; jobs in none are
        left out."""
        ...


class JobRequesters(Protocol):
    def __call__(self, session: Session, job_ids: Collection[int]) -> dict[int, int | None]:
        """Whose use these print jobs are, by job ID: the user ID of the requester of the
        request each job belongs to, or of the owner of the collection it was put in
        directly (None when the collection has none: Unassigned). Jobs in neither are left
        out."""
        ...
