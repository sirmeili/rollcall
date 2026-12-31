"""The request routes of the Rust front door (`server-rs/src/print_requests/`), as far as the tests
of what is still in Python need them.

Reading a request, moving it and changing its holds are what the MCP tools do in Python, so these
call the same functions, and test them. Submitting, marking a request next to print and setting
its job count are only in Rust. Here they write what it would to the database, and check nothing:
its own tests are in `server-rs/tests/`."""

from collections.abc import Callable
from datetime import datetime
from math import ceil
from typing import Annotated, Any
from uuid import UUID

from fastapi import APIRouter, Body, Depends, FastAPI, Query, Request
from sqlalchemy import delete
from sqlalchemy.orm import Session

from rollcall.api import request_holds, requests
from rollcall.api.request_schemas import HoldIn, MoveIn, RequestOut, RequestRowOut
from rollcall.api.request_views import request_out
from rollcall.api.requests import PrintingCaller, Requests, RequestsCaller, SubmittingCaller
from rollcall.auth import DbSession, Principal
from rollcall.db.models import Printer, User
from rollcall.db.request_models import (
    FilamentChoice,
    HoldShare,
    NextToPrint,
    PrintRequest,
    RequestHistory,
    RequestUpload,
)
from rollcall.db.types import utcnow
from rollcall.domain.enums import HistoryKind, NotificationKind, RequestStatus
from rollcall.notifications.notification import Notification
from rollcall.print_requests import filament, printing, request_collections
from rollcall.print_requests.interface import Gate, Tab
from rollcall.services import holds
from rollcall.services.catalog_links import load_index

router = APIRouter(prefix="/api/v1/requests")
MovingCaller = Annotated[Principal, Depends(requests.allowed(Gate.MOVE))]
HoldsCaller = Annotated[Principal, Depends(requests.allowed(Gate.HOLDS))]
Sent = Annotated[dict[str, Any], Body()]


def serve_requests(app: FastAPI) -> FastAPI:
    """Add the routes to the app, which it returns."""
    app.include_router(router)
    return app


# What the MCP tools do too


@router.get("")
def list_requests(
    caller: RequestsCaller,
    print_requests: Requests,
    tab: Tab = Tab.ACTIVE,
    status: Annotated[list[RequestStatus] | None, Query()] = None,
    mine: bool = False,
) -> list[RequestRowOut]:
    return requests.list_requests(caller, print_requests, tab, status, mine)


@router.get("/{request_id}")
def read(request_id: int, caller: RequestsCaller, print_requests: Requests) -> RequestOut:
    return requests.read(request_id, caller, print_requests)


@router.post("/{request_id}/moves")
def make_move(
    request_id: int, body: MoveIn, caller: MovingCaller, print_requests: Requests
) -> RequestOut:
    return requests.make_move(request_id, body, caller, print_requests)


@router.post("/{request_id}/choices/{choice_id}/holds")
def add_hold(
    request_id: int, choice_id: int, body: HoldIn, caller: HoldsCaller, print_requests: Requests
) -> RequestOut:
    return request_holds.add_hold(request_id, choice_id, body, caller, print_requests)


@router.put("/{request_id}/holds/{hold_id}")
def change_hold(
    request_id: int, hold_id: int, body: HoldIn, caller: HoldsCaller, print_requests: Requests
) -> RequestOut:
    return request_holds.change_hold(request_id, hold_id, body, caller, print_requests)


@router.delete("/{request_id}/holds/{hold_id}")
def remove_hold(
    request_id: int,
    hold_id: int,
    from_status: RequestStatus,
    caller: HoldsCaller,
    print_requests: Requests,
) -> RequestOut:
    return request_holds.remove_hold(request_id, hold_id, from_status, caller, print_requests)


# What only the front door does


def _shown(caller: Principal, print_requests: Requests, request: PrintRequest) -> RequestOut:
    return request_out(print_requests.detail(caller, request.id))


@router.post("", status_code=201)
def submit(
    http: Request,
    sent: Sent,
    caller: SubmittingCaller,
    session: DbSession,
    print_requests: Requests,
) -> RequestOut:
    """A new request, of which Editors and Admins are told."""
    now = utcnow()
    request = PrintRequest(
        requester=caller.user,
        title=sent["title"],
        notes=sent["notes"],
        quantity=sent["quantity"],
        needed_by=sent["needed_by"] and datetime.fromisoformat(sent["needed_by"]).date(),
        priority=sent["priority"],
        link=sent["link"],
        status=RequestStatus.SUBMITTED,
        choices=[
            _choice(session, position, **choice) for position, choice in enumerate(sent["choices"])
        ],
        history=[RequestHistory(kind=HistoryKind.SUBMITTED, user=caller.user, at=now)],
        created_at=now,
        updated_at=now,
    )
    if sent.get("upload_id"):
        _take_file(session, request, UUID(sent["upload_id"]))
    session.add(request)
    session.flush()
    request_collections.place(session, caller, request, sent.get("collection_id"), now)
    session.commit()
    http.app.state.notifier.send(session, lambda: [_new_request(request)])
    return _shown(caller, print_requests, request)


def _choice(
    session: Session,
    position: int,
    note: str = "",
    product_id: int | None = None,
    catalog_color: str | None = None,
    model_filament: int | None = None,
) -> FilamentChoice:
    choice = FilamentChoice(
        position=position, product_id=product_id, note=note, model_filament=model_filament
    )
    if catalog_color is not None:
        color = load_index(session).colors[catalog_color]
        choice.catalog_uuid = color.uuid
        choice.catalog_line = color.line
        choice.catalog_name = color.name
        choice.catalog_hexes = color.hexes
    return choice


def _take_file(session: Session, request: PrintRequest, upload_id: UUID) -> None:
    upload = session.get_one(RequestUpload, upload_id)
    request.file_stored_name = upload.stored_name
    request.file_name = upload.file_name
    request.file_size = upload.size
    request.file_sha256 = upload.sha256
    request.file_kind = upload.kind
    request.model_details = upload.model_details
    session.delete(upload)


def _new_request(request: PrintRequest) -> Notification:
    name = request.requester.username
    return Notification(
        NotificationKind.NEW_REQUEST,
        subject=f"New print request from {name}: {request.title}",
        sentence=f'{name} submitted a new print request: "{request.title}".',
        path=f"/requests/{request.id}",
        link_text="Open the request",
        actor=request.requester,
    )


def _change(
    session: Session, request_id: int, change: Callable[[PrintRequest], None]
) -> PrintRequest:
    request = session.get_one(PrintRequest, request_id)
    change(request)
    session.commit()
    return request


@router.post("/{request_id}/next-to-print")
def mark_next_to_print(
    request_id: int,
    sent: Sent,
    caller: PrintingCaller,
    session: DbSession,
    print_requests: Requests,
) -> RequestOut:
    """Mark the request on a printer, in place of the request that was."""

    def mark(request: PrintRequest) -> None:
        now = utcnow()
        printer = session.get_one(Printer, sent["printer_id"])
        session.execute(delete(NextToPrint).where(NextToPrint.printer_id == printer.id))
        request.marks.append(NextToPrint(printer=printer, printer_name=printer.name, marked_at=now))
        _record(request, HistoryKind.NEXT_TO_PRINT, caller.user, now, to_value=printer.name)
        _set_count(session, request, sent.get("job_count", 1), caller.user, now)

    return _shown(caller, print_requests, _change(session, request_id, mark))


@router.put("/{request_id}/job-count")
def set_job_count(
    request_id: int,
    sent: Sent,
    caller: PrintingCaller,
    session: DbSession,
    print_requests: Requests,
) -> RequestOut:
    """Another job count, above the jobs that have finished."""

    def count(request: PrintRequest) -> None:
        _set_count(session, request, sent["job_count"], caller.user, utcnow())

    return _shown(caller, print_requests, _change(session, request_id, count))


def _set_count(
    session: Session, request: PrintRequest, count: int, user: User | None, now: datetime
) -> None:
    """Store the job count, and what each job that is still to print takes of each hold."""
    if count != request.job_count:
        values = {"from_value": str(request.job_count), "to_value": str(count)}
        _record(request, HistoryKind.JOB_COUNT_CHANGED, user, now, **values)
        request.job_count = count
    progress = printing.progress(request)
    jobs_left = count - (progress.finished if progress else 0)
    for choice in request.choices:
        for hold in holds.active_holds(session, filament.holder(choice)):
            session.merge(HoldShare(hold_id=hold.id, grams=ceil(hold.grams / jobs_left)))


def _record(
    request: PrintRequest, kind: HistoryKind, user: User | None, now: datetime, **values: str
) -> None:
    request.history.append(RequestHistory(kind=kind, user=user, at=now, **values))
    request.updated_at = now
