"""Print requests (ADR-0014, ADR-0017).

The Requests pages are for Editors and Admins (every request), Requesters, and anyone who
has made a request (their own). Submitting and editing need Requester; changing priority
needs Editor; moving a request is for the people the pipeline names. Another user's request
answers 404, so its existence isn't revealed.

A Print Requests refusal answers, from every request route, with its kind's status code
(`refused`): its message, or for INVALID each field's problem under `problems`.
"""

from collections.abc import Callable
from typing import Annotated

from fastapi import APIRouter, Depends, Query, Request, status
from fastapi.responses import JSONResponse

from rollcall.api.request_schemas import (
    JobCountIn,
    MoveIn,
    NextToPrintIn,
    PriorityIn,
    RequestEdit,
    RequestIn,
    RequestOut,
    RequestRowOut,
    SubmittedCountOut,
)
from rollcall.api.request_views import request_out, row_out
from rollcall.auth import AnyPrincipal, DbSession, Principal
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests.interface import (
    ChoiceInput,
    Gate,
    Kind,
    PrintRequests,
    Refused,
    RequestFields,
    Tab,
)

router = APIRouter(prefix="/requests", tags=["requests"])

STATUS = {
    Kind.NOT_FOUND: status.HTTP_404_NOT_FOUND,
    Kind.FORBIDDEN: status.HTTP_403_FORBIDDEN,
    Kind.STALE: status.HTTP_409_CONFLICT,
    Kind.INVALID: status.HTTP_422_UNPROCESSABLE_CONTENT,
}


def refusal_detail(exc: Refused) -> str | dict[str, dict[str, str]]:
    """A refusal's `detail`: its message, or for INVALID each field's problem."""
    return {"problems": exc.problems} if exc.kind is Kind.INVALID else exc.message


async def refused(request: Request, exc: Exception) -> JSONResponse:
    """The app's handler for a Print Requests refusal."""
    assert isinstance(exc, Refused)  # noqa: S101 - registered for this type
    return JSONResponse(status_code=STATUS[exc.kind], content={"detail": refusal_detail(exc)})


def print_requests(http: Request, session: DbSession) -> PrintRequests:
    """Print Requests for this HTTP request, bound to its session."""
    return PrintRequests(session, http.app.state.print_requests)


Requests = Annotated[PrintRequests, Depends(print_requests)]


def allowed(gate: Gate) -> Callable[..., Principal]:
    """A dependency that refuses a caller Print Requests doesn't let through the gate, before
    the body is read."""

    def dependency(caller: AnyPrincipal, requests: Requests) -> Principal:
        requests.check(caller, gate)
        return caller

    return dependency


RequestsCaller = Annotated[Principal, Depends(allowed(Gate.OPEN))]
SubmittingCaller = Annotated[Principal, Depends(allowed(Gate.SUBMIT))]
EditingCaller = Annotated[Principal, Depends(allowed(Gate.EDIT))]
MovingCaller = Annotated[Principal, Depends(allowed(Gate.MOVE))]
PriorityCaller = Annotated[Principal, Depends(allowed(Gate.PRIORITY))]
CountingCaller = Annotated[Principal, Depends(allowed(Gate.COUNT))]
HoldsCaller = Annotated[Principal, Depends(allowed(Gate.HOLDS))]
PhotosCaller = Annotated[Principal, Depends(allowed(Gate.PHOTOS))]
PrintingCaller = Annotated[Principal, Depends(allowed(Gate.PRINTING))]


def _fields(body: RequestIn) -> RequestFields:
    return RequestFields(
        title=body.title,
        notes=body.notes,
        quantity=body.quantity,
        needed_by=body.needed_by,
        priority=body.priority,
        link=body.link,
        choices=[
            ChoiceInput(c.product_id, c.catalog_color, c.note, c.model_filament)
            for c in body.choices
        ],
        upload_id=body.upload_id,
        remove_file=isinstance(body, RequestEdit) and body.remove_file,
        collection_id=body.collection_id,
        keeps_collection=isinstance(body, RequestEdit)
        and "collection_id" not in body.model_fields_set,
    )


@router.get("", response_model=list[RequestRowOut])
def list_requests(
    caller: RequestsCaller,
    requests: Requests,
    tab: Tab = Tab.ACTIVE,
    status_: Annotated[list[RequestStatus] | None, Query(alias="status")] = None,
    mine: bool = False,
    collection: int | None = None,
) -> list[RequestRowOut]:
    """Every request for Editors and Admins, otherwise the caller's own. The Active tab is
    most urgent first, then by needed-by date (no date last), then oldest first; the Closed
    tab is the latest move first. Editors and Admins may keep only some open statuses
    (`status`, repeated) or only their own requests (`mine`). Anyone may keep only one
    collection's requests (`collection`), from the collections they can see."""
    rows = requests.list(caller, tab, status_ or [], mine, collection)
    return [row_out(row) for row in rows]


@router.get("/count", response_model=SubmittedCountOut)
def submitted_count(caller: CountingCaller, requests: Requests) -> SubmittedCountOut:
    """The Submitted requests, for the Requests link's count."""
    return SubmittedCountOut(submitted=requests.submitted_count(caller))


@router.post("", response_model=RequestOut, status_code=status.HTTP_201_CREATED)
def submit(body: RequestIn, caller: SubmittingCaller, requests: Requests) -> RequestOut:
    return request_out(requests.submit(caller, _fields(body)))


@router.get("/{request_id}", response_model=RequestOut)
def read(request_id: int, caller: RequestsCaller, requests: Requests) -> RequestOut:
    return request_out(requests.detail(caller, request_id))


@router.patch("/{request_id}", response_model=RequestOut)
def edit(
    request_id: int, body: RequestEdit, caller: EditingCaller, requests: Requests
) -> RequestOut:
    """The requester edits every field again, while the request is Submitted."""
    return request_out(requests.edit(caller, request_id, _fields(body)))


@router.post("/{request_id}/priority", response_model=RequestOut)
def change_priority(
    request_id: int, body: PriorityIn, caller: PriorityCaller, requests: Requests
) -> RequestOut:
    return request_out(requests.change_priority(caller, request_id, body.priority))


@router.post("/{request_id}/moves", response_model=RequestOut)
def make_move(
    request_id: int, body: MoveIn, caller: MovingCaller, requests: Requests
) -> RequestOut:
    """Move the request to another status, saving any photo uploads with a move that takes
    them (Done). Approve takes grams for every filament choice, holds them and moves on by
    itself to Queued or Waiting on Filament; Done, Failed and Cancelled release its holds.
    It answers 409 when the request is no longer in `from_status`, and 403 when the pipeline
    has no such move for the caller. Nothing is saved when it is refused."""
    return request_out(
        requests.move(
            caller,
            request_id,
            body.from_status,
            body.to_status,
            grams=body.grams,
            note=body.note,
            photo_ids=body.photo_ids,
        )
    )


@router.post("/{request_id}/next-to-print", response_model=RequestOut)
def mark_next_to_print(
    request_id: int, body: NextToPrintIn, caller: PrintingCaller, requests: Requests
) -> RequestOut:
    """Mark the request Next to print on a printer, with its job count (1 unless given): the
    next print job that starts there is the request's. A printer has one mark, which this
    replaces. For signed-in Editors and Admins, while the request is Queued, or Waiting on
    Filament with a print job in this attempt. It answers 409 when the request is no longer
    in `from_status`, 403 when it can't be marked, and 422 for an unknown printer or a job
    count out of range."""
    return request_out(
        requests.mark_next_to_print(
            caller, request_id, body.printer_id, seen=body.from_status, job_count=body.job_count
        )
    )


@router.put("/{request_id}/job-count", response_model=RequestOut)
def set_job_count(
    request_id: int, body: JobCountIn, caller: PrintingCaller, requests: Requests
) -> RequestOut:
    """Change how many finished print jobs the current attempt needs: 1 to 1,000. To the
    jobs it has finished, or below, it becomes the jobs finished and the request moves to
    Done, releasing what's left of its holds. For signed-in Editors and Admins, while the
    request is Waiting on Filament, Queued or Printing."""
    return request_out(
        requests.set_job_count(caller, request_id, seen=body.from_status, job_count=body.job_count)
    )
