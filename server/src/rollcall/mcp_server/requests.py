"""Print request tools: the request list and request reads. Print Requests is reached only
through its interface, as the request routes reach it (ADR-0023)."""

from pydantic import BaseModel, Field

from rollcall.api import requests
from rollcall.api.request_schemas import RequestOut, RequestRowOut
from rollcall.domain.enums import RequestStatus, Role
from rollcall.mcp_server.tool import Tool, ToolCall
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


class RequestId(BaseModel):
    request_id: int = Field(description="The print request's ID, from request_list.")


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
