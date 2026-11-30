"""The print requests the Printer page names, as it shows them: read through the
`JobRequestReader` wired in at start (`services/job_requests.py`, ADR-0020)."""

from pydantic import BaseModel, Field

from rollcall.domain.enums import RequestStatus
from rollcall.services.job_requests import JobRequest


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
