"""Fixing print jobs after the fact (#355): linking a print job to a request afterwards,
unlinking it, and correcting a job's result.

For signed-in Editors and Admins only; tokens are refused, since a change records who made
it. Linking and unlinking name the status the caller saw the request in, and answer 409
when it has moved on (or the job was linked meanwhile), 403 when the request's status
doesn't allow it, and 404 for a job that isn't there or isn't the request's. A correction
answers 403 for a job still running or of a closed request. Nothing is saved when it is
refused.
"""

from fastapi import APIRouter, Response, status

from rollcall.api.request_schemas import PrintJobLinkIn, PrintJobResultIn, RequestOut
from rollcall.api.request_views import request_out
from rollcall.api.requests import PrintingCaller, Requests
from rollcall.domain.enums import RequestStatus

router = APIRouter(tags=["requests"])


@router.post("/requests/{request_id}/print-jobs", response_model=RequestOut)
def link_print_job(
    request_id: int, body: PrintJobLinkIn, caller: PrintingCaller, requests: Requests
) -> RequestOut:
    """Link a print job that belongs to no request to this one, while it is Queued or
    Waiting on Filament. It counts as if it had been linked live: a running job moves the
    request to Printing, and a finished one takes its share off the holds and may move it to
    Done."""
    return request_out(
        requests.link_print_job(caller, request_id, body.print_job_id, seen=body.from_status)
    )


@router.delete("/requests/{request_id}/print-jobs/{job_id}", response_model=RequestOut)
def unlink_print_job(
    request_id: int,
    job_id: int,
    from_status: RequestStatus,
    caller: PrintingCaller,
    requests: Requests,
) -> RequestOut:
    """Unlink one of the request's print jobs, while it is Queued, Waiting on Filament or
    Printing, putting back the hold share its finish took. `from_status` names the status the
    caller saw the request in."""
    return request_out(requests.unlink_print_job(caller, request_id, job_id, seen=from_status))


@router.put("/print-jobs/{job_id}/result", status_code=status.HTTP_204_NO_CONTENT)
def correct_print_job(
    job_id: int, body: PrintJobResultIn, caller: PrintingCaller, requests: Requests
) -> Response:
    """Correct a print job's result to finished or failed, or settle one whose end wasn't
    seen. A job of an open request recounts it, and may move it to Done."""
    requests.correct_print_job(caller, job_id, body.result)
    return Response(status_code=status.HTTP_204_NO_CONTENT)
