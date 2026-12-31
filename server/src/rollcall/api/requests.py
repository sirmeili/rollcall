"""Print requests (ADR-0014, ADR-0017): what the request routes share, and the reads and moves of
the MCP tools.

The Rust front door (`server-rs/src/print_requests/`) serves the requests themselves. The routes
still here are about their files, photos, print jobs and collections. Another user's request
answers 404, so its existence isn't revealed.

A Print Requests refusal answers, from every request route, with its kind's status code
(`refused`): its message, or for INVALID each field's problem under `problems`.
"""

from collections.abc import Callable
from typing import Annotated

from fastapi import Depends, Request, status
from fastapi.responses import JSONResponse

from rollcall.api.request_schemas import MoveIn, RequestOut, RequestRowOut
from rollcall.api.request_views import request_out, row_out
from rollcall.auth import AnyPrincipal, DbSession, Principal
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests.interface import Gate, Kind, PrintRequests, Refused, Tab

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
PhotosCaller = Annotated[Principal, Depends(allowed(Gate.PHOTOS))]
PrintingCaller = Annotated[Principal, Depends(allowed(Gate.PRINTING))]


# The MCP tools call these. The Rust front door answers the same for the web app and the phone, so
# a change to one is made in both.


def list_requests(
    caller: Principal,
    requests: PrintRequests,
    tab: Tab = Tab.ACTIVE,
    statuses: list[RequestStatus] | None = None,
    mine: bool = False,
) -> list[RequestRowOut]:
    """Every request for Editors and Admins, otherwise the caller's own. The Active tab is
    most urgent first, then by needed-by date (no date last), then oldest first; the Closed
    tab is the latest move first. Editors and Admins may keep only some open statuses or only
    their own requests (`mine`)."""
    return [row_out(row) for row in requests.list(caller, tab, statuses or [], mine)]


def read(request_id: int, caller: Principal, requests: PrintRequests) -> RequestOut:
    return request_out(requests.detail(caller, request_id))


def make_move(
    request_id: int, body: MoveIn, caller: Principal, requests: PrintRequests
) -> RequestOut:
    """Move the request to another status, saving any photo uploads with a move that takes
    them (Done). Approve takes grams for every filament choice, holds them and moves on by
    itself to Queued or Waiting on Filament; Done, Failed and Cancelled release its holds.
    It is refused when the request is no longer in `from_status`, and when the pipeline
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
