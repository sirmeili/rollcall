"""Print request tools: the request list and request reads, the request move and the three
hold changes. Print Requests is reached only through its interface, as the request routes
reach it (ADR-0023)."""

from pydantic import BaseModel, Field

from rollcall.api import request_holds, requests
from rollcall.api.request_schemas import HoldIn, MoveIn, RequestOut, RequestRowOut
from rollcall.domain.enums import RequestStatus, Role
from rollcall.mcp_server.tool import RequestId, Tool, ToolCall
from rollcall.print_requests.interface import PrintRequests, Tab


def _print_requests(call: ToolCall) -> PrintRequests:
    return requests.print_requests(call.request, call.session)


class RequestFilters(BaseModel):
    tab: Tab = Field(
        default=Tab.ACTIVE,
        description="active: the open requests, most urgent first, then by needed-by date "
        "(no date last), then oldest first. closed: Picked Up, Rejected and Cancelled, "
        "latest move first.",
    )
    status: list[RequestStatus] = Field(
        default_factory=list,
        description="On the active tab, keep only these open request statuses; empty "
        "keeps them all.",
    )
    mine: bool = Field(default=False, description="Keep only the caller's own requests.")


def _request_list(call: ToolCall, arguments: RequestFilters) -> list[RequestRowOut]:
    return requests.list_requests(
        call.caller, _print_requests(call), arguments.tab, arguments.status, arguments.mine
    )


REQUEST_LIST = Tool(
    name="request_list",
    description="List print requests with their request status and priority, as the "
    "request list read (GET /api/v1/requests) does, with its filters and order.",
    role=Role.EDITOR,
    arguments=RequestFilters,
    result=list[RequestRowOut],
    run=_request_list,
)


def _request_get(call: ToolCall, arguments: RequestId) -> RequestOut:
    return requests.read(arguments.request_id, call.caller, _print_requests(call))


REQUEST_GET = Tool(
    name="request_get",
    description="One print request in full, with its filament choices and each choice's "
    "holds (grams of a spool kept for it), as the request read "
    "(GET /api/v1/requests/{request_id}) gives it.",
    role=Role.EDITOR,
    arguments=RequestId,
    result=RequestOut,
    run=_request_get,
)


FROM_STATUS_DESCRIPTION = (
    "The request status the request was in when you read it; the change is refused if it has "
    "moved on since."
)


class RequestMove(BaseModel):
    """A move's arguments: the move REST makes (POST /api/v1/requests/{request_id}/moves),
    without photos."""

    request_id: int = Field(description="The print request's ID, from request_list.")
    from_status: RequestStatus = Field(description=FROM_STATUS_DESCRIPTION)
    to_status: RequestStatus = Field(
        description="The request status to move it to: one of the request's moves, which "
        "request_get lists for you."
    )
    note: str = Field(
        default="",
        description="A note, or the reason, which a move with reason_required (such as "
        "Reject) must have. Up to 500 characters.",
    )
    grams: dict[int, int] = Field(
        default_factory=dict,
        description="Approve only: the grams for each filament choice, by its ID, for the "
        "whole quantity.",
    )


def _request_set_status(call: ToolCall, arguments: RequestMove) -> RequestOut:
    body = MoveIn(
        from_status=arguments.from_status,
        to_status=arguments.to_status,
        note=arguments.note,
        grams=arguments.grams,
    )
    return requests.make_move(arguments.request_id, body, call.caller, _print_requests(call))


REQUEST_SET_STATUS = Tool(
    name="request_set_status",
    description="Move a print request to another request status, as the request move "
    "(POST /api/v1/requests/{request_id}/moves) does, with its allowed moves, required "
    "reasons and role rules, recorded under this token's name. Approve takes grams for each "
    "filament choice and moves on by itself to Queued or Waiting on Filament. Takes no "
    "photos. Gives the request as it now stands.",
    role=Role.EDITOR,
    arguments=RequestMove,
    result=RequestOut,
    run=_request_set_status,
)


class HoldAdd(BaseModel):
    request_id: int = Field(description="The print request's ID.")
    choice_id: int = Field(description="The filament choice's ID, from request_get.")
    from_status: RequestStatus = Field(description=FROM_STATUS_DESCRIPTION)
    spool_id: int = Field(description="A Sealed or Open spool's ID, of any product.")
    grams: int = Field(description="The grams to hold: no more than the spool has available.")


def _hold_add(call: ToolCall, arguments: HoldAdd) -> RequestOut:
    return request_holds.add_hold(
        arguments.request_id,
        arguments.choice_id,
        _hold_in(arguments),
        call.caller,
        _print_requests(call),
    )


HOLD_ADD = Tool(
    name="hold_add",
    description="Hold grams of a spool for a filament choice of a print request, as adding a "
    "hold (POST /api/v1/requests/{request_id}/choices/{choice_id}/holds) does, recorded "
    "under this token's name. Gives the request as it now stands.",
    role=Role.EDITOR,
    arguments=HoldAdd,
    result=RequestOut,
    run=_hold_add,
)


class HoldSet(BaseModel):
    request_id: int = Field(description="The print request's ID.")
    hold_id: int = Field(description="The hold's ID, from the request's holds in request_get.")
    from_status: RequestStatus = Field(description=FROM_STATUS_DESCRIPTION)
    spool_id: int = Field(
        description="The spool to hold: the hold's own spool_id to keep it, or another "
        "Sealed or Open spool's ID."
    )
    grams: int = Field(description="The grams to hold: no more than the spool has available.")


def _hold_in(arguments: HoldAdd | HoldSet) -> HoldIn:
    """A new hold's spool and grams as hold_add and hold_set take them, as the REST routes
    take them."""
    return HoldIn(
        from_status=arguments.from_status, spool_id=arguments.spool_id, grams=arguments.grams
    )


def _hold_set(call: ToolCall, arguments: HoldSet) -> RequestOut:
    return request_holds.change_hold(
        arguments.request_id,
        arguments.hold_id,
        _hold_in(arguments),
        call.caller,
        _print_requests(call),
    )


HOLD_SET = Tool(
    name="hold_set",
    description="Replace a hold with grams of a spool, the same one or another, as changing a "
    "hold (PUT /api/v1/requests/{request_id}/holds/{hold_id}) does, recorded under this "
    "token's name. Gives the request as it now stands.",
    role=Role.EDITOR,
    arguments=HoldSet,
    result=RequestOut,
    run=_hold_set,
)


class HoldRelease(BaseModel):
    request_id: int = Field(description="The print request's ID.")
    hold_id: int = Field(description="The hold's ID, from the request's holds in request_get.")
    from_status: RequestStatus = Field(description=FROM_STATUS_DESCRIPTION)


def _hold_release(call: ToolCall, arguments: HoldRelease) -> RequestOut:
    return request_holds.remove_hold(
        arguments.request_id,
        arguments.hold_id,
        arguments.from_status,
        call.caller,
        _print_requests(call),
    )


HOLD_RELEASE = Tool(
    name="hold_release",
    description="Release a hold, so its grams are available again, as removing a hold "
    "(DELETE /api/v1/requests/{request_id}/holds/{hold_id}) does, recorded under this "
    "token's name. Gives the request as it now stands.",
    role=Role.EDITOR,
    arguments=HoldRelease,
    result=RequestOut,
    run=_hold_release,
)
