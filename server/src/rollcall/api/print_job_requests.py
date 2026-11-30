"""The print requests the Printer page names: each printer's Next to print request, and the
request a print job belongs to.

Print jobs name no request, and Inventory never imports Print Requests (ADR-0014). So the
app wires in a `JobRequestReader` at start (`print_requests/job_requests.py`) that answers
both (ADR-0020).
"""

from collections.abc import Collection
from dataclasses import dataclass
from typing import Protocol

from pydantic import BaseModel, Field
from sqlalchemy.orm import Session

from rollcall.domain.enums import Priority, RequestStatus


@dataclass(frozen=True)
class JobRequest:
    id: int
    title: str
    # The current attempt's print jobs, while it has one: "finished of job_count printed".
    finished: int | None
    failed: int | None
    job_count: int | None
    # For Home Assistant's request sensor (#357): the requester's username, the name users
    # go by, and the request's priority.
    requester: str
    priority: Priority
    # For unlinking from the Printer page, which names the status it saw (#355).
    status: RequestStatus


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


class ProgressOut(BaseModel):
    finished: int
    failed: int
    job_count: int


class JobRequestOut(BaseModel):
    id: int
    title: str
    status: RequestStatus
    progress: ProgressOut | None = Field(
        description="The current attempt's print jobs, while it has one"
    )


def job_request_out(found: JobRequest | None) -> JobRequestOut | None:
    if found is None:
        return None
    progress = None
    if found.finished is not None and found.failed is not None and found.job_count is not None:
        progress = ProgressOut(
            finished=found.finished, failed=found.failed, job_count=found.job_count
        )
    return JobRequestOut(id=found.id, title=found.title, status=found.status, progress=progress)
