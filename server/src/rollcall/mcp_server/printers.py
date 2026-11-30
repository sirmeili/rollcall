"""Printer tools: what each printer is printing and what is loaded in its AMS, as the printer
status read gives it."""

from pydantic import BaseModel

from rollcall.api import print_jobs
from rollcall.api.print_jobs import PrinterStatus
from rollcall.domain.enums import Role
from rollcall.mcp_server.tool import Tool, ToolCall


class NoArguments(BaseModel):
    pass


def _printer_status(call: ToolCall, arguments: NoArguments) -> list[PrinterStatus]:
    return print_jobs.printer_status(call.request, call.caller, call.session)


PRINTER_STATUS = Tool(
    name="printer_status",
    description="Each printer, by name: its link status (connection, and whether it reported "
    "in the last 5 minutes), its current job (name, state, progress, the AMS slot in use and "
    "the print request it belongs to) and its AMS slots with the spool loaded in each, as the "
    "printer status read (GET /api/v1/printers/status) does.",
    role=Role.EDITOR,
    arguments=NoArguments,
    result=list[PrinterStatus],
    run=_printer_status,
)
