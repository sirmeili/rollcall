"""check_request: whether a print request's filament is held, from the request read."""

from pydantic import BaseModel, Field

from rollcall.api import requests
from rollcall.api.request_schemas import ChoiceOut
from rollcall.domain.enums import RequestStatus, Role
from rollcall.mcp_server.tool import RequestId, Tool, ToolCall


class ChoiceCheck(BaseModel):
    """One filament choice. The grams are null while the request holds no filament: before
    Approve, and once it is Printing or closed."""

    id: int
    name: str = Field(description="The product's name, or the catalog color's name and line.")
    product_id: int | None
    catalog_color: str | None
    wanted_g: int | None = Field(
        description="The grams for the whole quantity, from Approve; null until then."
    )
    held_g: int | None = Field(description="The grams its holds hold.")
    short_g: int | None = Field(description="The grams not yet held.")
    covered: bool | None = Field(description="Short 0 g.")
    available_g: int | None = Field(
        description="When short: the grams not held of the product it would be held on (0 "
        "with none)."
    )


class RequestCheck(BaseModel):
    id: int
    title: str
    status: RequestStatus
    choices: list[ChoiceCheck]


def _check(choice: ChoiceOut) -> ChoiceCheck:
    short = choice.short_g
    return ChoiceCheck(
        id=choice.id,
        name=choice.name,
        product_id=choice.product_id,
        catalog_color=choice.catalog_color,
        wanted_g=choice.grams,
        held_g=None if choice.holds is None else sum(hold.grams for hold in choice.holds),
        short_g=short,
        covered=None if short is None else short == 0,
        available_g=choice.available_g if short else None,
    )


def _check_request(call: ToolCall, arguments: RequestId) -> RequestCheck:
    print_requests = requests.print_requests(call.request, call.session)
    read = requests.read(arguments.request_id, call.caller, print_requests)
    return RequestCheck(
        id=read.id,
        title=read.title,
        status=read.status,
        choices=[_check(choice) for choice in read.choices],
    )


CHECK_REQUEST = Tool(
    name="check_request",
    description="Whether there is enough filament for a print request. For each filament "
    "choice: the grams wanted (from Approve), the grams held, the grams short and whether it "
    "is covered (short 0 g), and, when short, the grams of its product not yet held by any "
    "request. Built from the request read (GET /api/v1/requests/{request_id}); it does not "
    "use the model file's estimates.",
    role=Role.EDITOR,
    arguments=RequestId,
    result=RequestCheck,
    run=_check_request,
)
