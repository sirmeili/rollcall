"""The print requests the Printer page names, as it shows them: read through the
`JobRequestReader` wired in at start (`services/job_requests.py`, ADR-0020)."""

from pydantic import BaseModel, ConfigDict, Field

from rollcall.domain.enums import RequestStatus
from rollcall.services.job_requests import JobRequest


# Named as the API's document (`server-rs/src/api_docs/openapi.json`) names it. It got that name
# from beside the requests' own ProgressOut, whose routes are the Rust front door's now.
class rollcall__api__print_job_requests__ProgressOut(BaseModel):  # noqa: N801
    model_config = ConfigDict(title="ProgressOut")

    finished: int
    failed: int
    job_count: int


ProgressOut = rollcall__api__print_job_requests__ProgressOut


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
    return JobRequestOut.model_validate(found, from_attributes=True)
