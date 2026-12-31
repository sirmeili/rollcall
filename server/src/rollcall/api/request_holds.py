"""Changing a print request's holds by hand, for the MCP tools: a hold on a spool, a hold's
spool or grams, or removing a hold. The Rust front door (`server-rs/src/print_requests/`) does the
same for the web app, so a change to one is made in both.

For Editors and Admins, by machine token here, recorded under the token's name (ADR-0028). Each
change names the status the caller saw the request in, and is refused when it has moved on, when
the request isn't Approved, Waiting on Filament or Queued, and then for a choice or hold that
isn't the request's. Nothing is saved when it is refused, and no email is sent.
"""

from rollcall.api.request_schemas import HoldIn, RequestOut
from rollcall.api.request_views import request_out
from rollcall.auth import Principal
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests.interface import PrintRequests


def add_hold(
    request_id: int, choice_id: int, body: HoldIn, caller: Principal, requests: PrintRequests
) -> RequestOut:
    """Hold grams of a Sealed or Open spool, of any product, for a filament choice: no more
    than the spool has available."""
    return request_out(
        requests.add_hold(
            caller,
            request_id,
            choice_id,
            seen=body.from_status,
            spool_id=body.spool_id,
            grams=body.grams,
        )
    )


def change_hold(
    request_id: int, hold_id: int, body: HoldIn, caller: Principal, requests: PrintRequests
) -> RequestOut:
    """Replace a hold with grams of a spool, the same one or another, releasing it."""
    return request_out(
        requests.change_hold(
            caller,
            request_id,
            hold_id,
            seen=body.from_status,
            spool_id=body.spool_id,
            grams=body.grams,
        )
    )


def remove_hold(
    request_id: int,
    hold_id: int,
    from_status: RequestStatus,
    caller: Principal,
    requests: PrintRequests,
) -> RequestOut:
    """Release a hold. `from_status` names the status the caller saw the request in."""
    return request_out(requests.remove_hold(caller, request_id, hold_id, seen=from_status))
