"""Correcting what a print job used on a spool by hand (#356), through the Print Requests
interface (ADR-0023).

For signed-in Editors and Admins; tokens are refused, since the figure records who set it.
It answers 404 for a job that doesn't exist or a spool it didn't use, 403 while the job runs,
and 422 for grams out of range.
"""

from fastapi import APIRouter

from rollcall.api.request_job_schemas import SpoolUsageOut
from rollcall.api.requests import PrintingCaller, Requests
from rollcall.api.schemas import Strict

router = APIRouter(prefix="/print-jobs", tags=["print jobs"])


class UsageIn(Strict):
    """The grams the job used on the spool: 0 to 10,000, checked by the action."""

    grams: int


@router.put("/{job_id}/usage/{spool_id}", response_model=list[SpoolUsageOut])
def correct_usage(
    job_id: int, spool_id: int, body: UsageIn, caller: PrintingCaller, requests: Requests
) -> list[SpoolUsageOut]:
    """Set the grams a print job used on a spool, replacing the AMS figure and the estimate.
    On a spool the AMS doesn't measure, grams left change by the difference. Answers the
    job's usage, every spool's."""
    return [
        SpoolUsageOut.model_validate(u, from_attributes=True)
        for u in requests.correct_usage(caller, job_id, spool_id, body.grams)
    ]
