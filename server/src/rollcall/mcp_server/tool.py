"""One MCP tool: the REST route it wraps, the role that route needs, its arguments and the
route's response model (ADR-0027)."""

from collections.abc import Callable
from dataclasses import dataclass, field
from typing import Any

import mcp_types as types
from pydantic import BaseModel, Field, create_model
from sqlalchemy.orm import Session
from starlette.requests import Request

from rollcall.auth import Principal
from rollcall.domain.enums import Role


class NoArguments(BaseModel):
    """The arguments of a tool that takes none."""


class RequestId(BaseModel):
    """The arguments of a tool that takes one print request."""

    request_id: int = Field(description="The print request's ID, from request_list.")


@dataclass(frozen=True)
class ToolCall:
    """What a tool runs with: the machine token's caller, a database session the tool
    commits if it writes, and the HTTP request to /mcp (for the app's state)."""

    caller: Principal
    session: Session
    request: Request


@dataclass(frozen=True)
class Tool[Arguments: BaseModel]:
    """`run` makes the route's one service call; `result` is the route's response model,
    such as `list[ProductSummary]`. A token is offered the tool only if its role allows
    `role`, the role the route requires."""

    name: str
    description: str
    role: Role
    arguments: type[Arguments]
    result: Any
    run: Callable[[ToolCall, Arguments], Any]
    # Structured content must be a JSON object, so the result goes under "result".
    _output: type[BaseModel] = field(init=False, repr=False)

    def __post_init__(self) -> None:
        output = create_model(f"{self.name}_result", result=(self.result, ...))
        object.__setattr__(self, "_output", output)

    def allows(self, caller: Principal) -> bool:
        return caller.role is not None and caller.role.allows(self.role)

    def definition(self) -> types.Tool:
        return types.Tool(
            name=self.name,
            description=self.description,
            input_schema=self.arguments.model_json_schema(),
            output_schema=self._output.model_json_schema(),
        )

    def structured(self, value: Any) -> dict[str, Any]:
        """`value` as JSON, the same as the route's response."""
        return self._output(result=value).model_dump(mode="json", by_alias=True)
