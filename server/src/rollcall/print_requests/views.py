"""Print requests as a caller sees them: a request's detail and a row of the Requests list,
already filtered for the viewer. Plain dataclasses; the routes map them onto their responses.

Only Editors and Admins see a choice's grams, what it is short, its holds and the grams
available for it, and only Admins the grams its model file suggests for Approve. Anyone
else is told only whether it is held, and for them a Queued request is always held: one
left short stays Queued.
"""

from dataclasses import dataclass
from datetime import date, datetime
from uuid import UUID

from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.db.request_models import FilamentChoice, PrintRequest, RequestHistory
from rollcall.domain.enums import (
    HistoryKind,
    ModelFileKind,
    ModelSource,
    PrintJobResult,
    Priority,
    RequestStatus,
)
from rollcall.print_requests import filament, needs, printing
from rollcall.print_requests.access import (
    is_admin,
    may_change_holds,
    may_change_photos,
    may_edit,
    may_put_requests_in,
    may_see_collection,
    movers,
    reads_collections,
    runs_printing,
    sees_every_request,
)
from rollcall.print_requests.choices import (
    ChoiceReader,
    ShownChoice,
    swatch,
)
from rollcall.print_requests.model_details import ModelDetails
from rollcall.print_requests.parts import Parts
from rollcall.print_requests.pipeline import allowed_moves, attempt
from rollcall.print_requests.printing import Progress
from rollcall.print_requests.read import model_source
from rollcall.print_requests.suggestions import SuggestedDetails, suggested_details
from rollcall.print_requests.usage_views import SpoolUsage, usage_of
from rollcall.services import holds, shopping_list
from rollcall.services.filament_cost import Tally, added_up
from rollcall.services.job_costs import job_costs
from rollcall.services.made_by import token_name
from rollcall.services.shopping_list import ItemStage, Stage

S = RequestStatus
# Where a print job can be linked to a request afterwards, and where its jobs can be unlinked or
# corrected: as the Rust front door has them (`server-rs/src/print_requests/fixing.rs`).
LINKABLE = (S.QUEUED, S.WAITING_ON_FILAMENT)
OPEN = (S.QUEUED, S.WAITING_ON_FILAMENT, S.PRINTING)


@dataclass(frozen=True)
class Requester:
    id: int
    username: str


@dataclass(frozen=True)
class Swatch:
    name: str
    # RRGGBB, the main color first.
    hexes: list[str]


@dataclass(frozen=True)
class RequestRow:
    """A request on the Requests list."""

    id: int
    title: str
    quantity: int
    needed_by: date | None
    priority: Priority
    status: RequestStatus
    requester: Requester
    model: ModelSource
    choices: list[Swatch]
    created_at: datetime
    # The current attempt's print jobs, while it has one.
    progress: Progress | None


@dataclass(frozen=True)
class ModelFile:
    name: str
    size: int
    kind: ModelFileKind
    # Not on disk (say, after restoring onto a fresh volume): it can't be downloaded.
    missing: bool


@dataclass(frozen=True)
class Photo:
    id: UUID
    name: str
    uploaded_at: datetime


@dataclass(frozen=True)
class Hold:
    """Grams held on one spool for a choice."""

    id: int
    spool_id: int
    product_id: int
    product_name: str
    grams: int


@dataclass(frozen=True)
class ShoppingStage:
    """A short choice's product's shopping list item stage."""

    stage: Stage
    product_id: int
    on_order: int
    need: int


@dataclass(frozen=True)
class ChoiceDetail:
    id: int
    # The choice with the stock and catalog as they are now.
    shown: ShownChoice
    # The model filament it is assigned to, by its number in the model file; None: unassigned.
    model_filament: int | None
    # For Admins only (RequestDetail.sees_suggested_grams), None for anyone else: what
    # Approve pre-fills, its model filament's grams times the quantity; None when unassigned
    # or the file has no grams for it.
    suggested_grams: int | None
    # Held in full, while the request holds filament; else None.
    held: bool | None
    # For Editors and Admins only; None for anyone else.
    grams: int | None
    short_g: int | None
    holds: list[Hold] | None
    available_g: int | None
    # While it is short, for anyone who sees the request.
    shopping: ShoppingStage | None


@dataclass(frozen=True)
class HistoryEntry:
    kind: HistoryKind
    username: str | None
    # The machine token that made it, even once revoked; "a token" for one with neither a
    # user nor a token that isn't automatic (token_name).
    token_name: str | None
    at: datetime
    fields: list[str] | None
    from_value: str | None
    to_value: str | None
    note: str | None
    automatic: bool
    # The printer whose print job made an automatic move.
    printer_name: str | None
    # The collection it was taken out of or moved from, and put or moved in, by their names
    # then.
    from_collection: str | None
    to_collection: str | None


@dataclass(frozen=True)
class RequestCollection:
    """The collection a request is in: its name for any person who sees the request; tokens
    read none."""

    id: int
    name: str
    # Open the collection's page: its owner, Editors and Admins.
    can_open: bool


@dataclass(frozen=True)
class RequestJob:
    """One of a request's print jobs."""

    id: int
    name: str | None
    # As it was named when the job ran.
    printer_name: str
    started_at: datetime
    ended_at: datetime | None
    # None while it runs.
    result: PrintJobResult | None
    # Whether a person corrected its result (#355).
    result_corrected: bool
    # What it used on each spool (#356); empty while it runs. None for a caller who doesn't
    # run printing: a Requester sees their request's print jobs, not their grams.
    usage: list[SpoolUsage] | None
    # Its grams used priced as Stats prices them (#385); None while it runs.
    filament_cost: Tally | None


@dataclass(frozen=True)
class AttemptJobs:
    attempt: int
    # Newest first.
    jobs: list[RequestJob]


@dataclass(frozen=True)
class Mark:
    """A printer the request is Next to print on."""

    printer_id: int
    printer_name: str


@dataclass(frozen=True)
class AllowedMove:
    """A move the caller may make now."""

    to_status: RequestStatus
    reason_required: bool
    photos: bool


@dataclass(frozen=True)
class RequestDetail:
    """A request as the caller sees it, with what they may do to it now."""

    id: int
    title: str
    notes: str
    quantity: int
    needed_by: date | None
    priority: Priority
    link: str | None
    status: RequestStatus
    requester: Requester
    file: ModelFile | None
    # The model file's details, with each model filament's suggested in-stock products, for
    # anyone who sees the request; None with no file, an STL, or a 3MF saved before 3MFs were
    # read.
    model_details: SuggestedDetails | None
    # Oldest first.
    photos: list[Photo]
    choices: list[ChoiceDetail]
    # Whether the caller is an Admin, who is given each choice's suggested_grams.
    sees_suggested_grams: bool
    # Newest first.
    history: list[HistoryEntry]
    created_at: datetime
    updated_at: datetime
    may_edit: bool
    may_change_priority: bool
    may_change_photos: bool
    may_change_holds: bool
    # The main next step first.
    moves: list[AllowedMove]
    attempt: int
    store_address: str
    # The current attempt's job count, and its print jobs' progress while it has one.
    job_count: int
    progress: Progress | None
    # Every attempt's print jobs, the current attempt first.
    print_jobs: list[AttemptJobs]
    # Its print jobs' filament costs added up, over every attempt (#385); None until one
    # has ended.
    filament_cost: Tally | None
    # For Editors and Admins only; empty for anyone else.
    next_to_print: list[Mark]
    may_mark_next_to_print: bool
    may_change_job_count: bool
    # Link a print job afterwards; unlink or correct the current attempt's (#355).
    may_link_print_job: bool
    may_fix_print_jobs: bool
    # Correct what its print jobs used (#356): a signed-in Editor or Admin.
    may_correct_usage: bool
    # The collection it is in, if any (ADR-0031).
    collection: RequestCollection | None
    # Put it in a collection, move it or take it out: its requester, Editors and Admins.
    may_change_collection: bool


def _requester(request: PrintRequest) -> Requester:
    return Requester(id=request.requester.id, username=request.requester.username)


def row_of(request: PrintRequest) -> RequestRow:
    return RequestRow(
        id=request.id,
        title=request.title,
        quantity=request.quantity,
        needed_by=request.needed_by,
        priority=request.priority,
        status=request.status,
        requester=_requester(request),
        model=model_source(request),
        choices=[Swatch(name=n, hexes=h) for n, h in map(swatch, request.choices)],
        created_at=request.created_at,
        progress=printing.progress(request),
    )


def _file(request: PrintRequest, parts: Parts) -> ModelFile | None:
    if request.file_stored_name is None or request.file_kind is None:
        return None
    return ModelFile(
        name=request.file_name or "",
        size=request.file_size or 0,
        kind=request.file_kind,
        missing=not parts.model_files.exists(request.file_stored_name),
    )


def _holds(session: Session, choice: FilamentChoice) -> list[Hold]:
    return [
        Hold(
            id=hold.id,
            spool_id=hold.spool_id,
            product_id=hold.spool.product_id,
            product_name=hold.spool.product.display_name,
            grams=hold.grams,
        )
        for hold in holds.active_holds(session, filament.holder(choice))
    ]


def _held(request: PrintRequest, short: int | None, staff: bool) -> bool | None:
    if short is None:
        return None
    return short == 0 or (not staff and request.status is RequestStatus.QUEUED)


def _stages(
    session: Session, caller: Principal, short: list[FilamentChoice]
) -> dict[int, ItemStage]:
    """The shopping list stage of each short choice's product, by product ID, counting the
    print requests. Reading the list clears the dismissals of products that need nothing any
    more; that is not saved here, since reading a request never writes (ADR-0023): the
    shopping list's own reads clear them again (ADR-0021)."""
    found = {filament.product_id(session, choice) for choice in short}
    product_ids = {product_id for product_id in found if product_id is not None}
    return shopping_list.stages(session, caller, needs.request_needs, product_ids)


def _stage(
    stages: dict[int, ItemStage], session: Session, choice: FilamentChoice
) -> ShoppingStage | None:
    product_id = filament.product_id(session, choice)
    found = stages.get(product_id) if product_id is not None else None
    if found is None:
        return None
    return ShoppingStage(
        stage=found.stage, product_id=found.product_id, on_order=found.on_order, need=found.need
    )


def _token_name(entry: RequestHistory) -> str | None:
    if entry.user is not None or entry.automatic:
        return None
    return token_name(entry.machine_token)


def _history(caller: Principal, request: PrintRequest) -> list[HistoryEntry]:
    names = reads_collections(caller)
    return [
        HistoryEntry(
            kind=entry.kind,
            username=entry.user.username if entry.user is not None else None,
            token_name=_token_name(entry),
            at=entry.at,
            fields=entry.fields,
            from_value=entry.from_value,
            to_value=entry.to_value,
            note=entry.note,
            automatic=entry.automatic,
            printer_name=entry.printer_name,
            from_collection=entry.from_collection if names else None,
            to_collection=entry.to_collection if names else None,
        )
        for entry in reversed(request.history)
    ]


def _print_jobs(
    request: PrintRequest, sees_grams: bool, costs: dict[int, Tally]
) -> list[AttemptJobs]:
    return [
        AttemptJobs(
            attempt=number,
            jobs=[
                RequestJob(
                    id=job.id,
                    name=job.name,
                    printer_name=job.printer_name,
                    started_at=job.started_at,
                    ended_at=job.ended_at,
                    result=job.result,
                    result_corrected=job.result_corrected,
                    usage=usage_of(job) if sees_grams else None,
                    filament_cost=costs.get(job.id),
                )
                for job in reversed(printing.attempt_jobs(request, number))
            ],
        )
        for number in range(attempt(request), 0, -1)
    ]


def _suggested_grams(
    details: ModelDetails | None, request: PrintRequest, choice: FilamentChoice
) -> int | None:
    grams = None if details is None else details.grams_of(choice.model_filament)
    return None if grams is None else grams * request.quantity


def _choices(
    session: Session,
    parts: Parts,
    caller: Principal,
    request: PrintRequest,
    details: ModelDetails | None,
    admin: bool,
) -> list[ChoiceDetail]:
    settings = parts.settings
    reader = ChoiceReader(session, settings.similarity_cutoff(), settings.store_address())
    staff = sees_every_request(caller)
    short_by_choice = filament.request_short(session, request)
    stages = _stages(session, caller, [c for c in request.choices if short_by_choice.get(c.id)])
    found = []
    for choice in request.choices:
        short = short_by_choice.get(choice.id)
        found.append(
            ChoiceDetail(
                id=choice.id,
                shown=reader.show(choice),
                model_filament=choice.model_filament,
                suggested_grams=_suggested_grams(details, request, choice) if admin else None,
                held=_held(request, short, staff),
                grams=choice.grams if staff else None,
                short_g=short if staff else None,
                holds=_holds(session, choice) if staff else None,
                available_g=filament.available(session, choice) if staff else None,
                shopping=_stage(stages, session, choice) if short else None,
            )
        )
    return found


def _collection(caller: Principal, request: PrintRequest) -> RequestCollection | None:
    found = request.collection
    if found is None or not reads_collections(caller):
        return None
    return RequestCollection(found.id, found.name, may_see_collection(caller, found))


def detail_of(
    session: Session, parts: Parts, caller: Principal, request: PrintRequest
) -> RequestDetail:
    """The request as the caller sees it. Reads only: nothing is saved."""
    costs = job_costs(session, [link.print_job_id for link in request.print_jobs])
    admin = is_admin(caller)
    details = ModelDetails.from_json(request.model_details)
    staff = sees_every_request(caller)
    printer = runs_printing(caller)
    return RequestDetail(
        id=request.id,
        title=request.title,
        notes=request.notes,
        quantity=request.quantity,
        needed_by=request.needed_by,
        priority=request.priority,
        link=request.link,
        status=request.status,
        requester=_requester(request),
        file=_file(request, parts),
        model_details=suggested_details(session, details, parts.settings.similarity_cutoff()),
        photos=[
            Photo(id=photo.id, name=photo.file_name, uploaded_at=photo.uploaded_at)
            for photo in request.photos
        ],
        choices=_choices(session, parts, caller, request, details, admin),
        sees_suggested_grams=admin,
        history=_history(caller, request),
        created_at=request.created_at,
        updated_at=request.updated_at,
        may_edit=may_edit(request, caller.user),
        may_change_priority=sees_every_request(caller) and not request.status.closed,
        may_change_photos=may_change_photos(caller, request),
        may_change_holds=may_change_holds(caller, request),
        moves=[
            AllowedMove(to_status=m.to_status, reason_required=m.needs_reason, photos=m.photos)
            for m in allowed_moves(request, movers(caller, request))
        ],
        attempt=attempt(request),
        store_address=parts.settings.store_address(),
        job_count=request.job_count,
        progress=printing.progress(request),
        print_jobs=_print_jobs(request, printer, costs),
        filament_cost=added_up(costs.values()),
        next_to_print=[
            Mark(printer_id=m.printer_id, printer_name=m.printer_name) for m in request.marks
        ]
        if staff
        else [],
        may_mark_next_to_print=printer and printing.markable(request),
        may_change_job_count=printer and printing.countable(request),
        may_link_print_job=printer and request.status in LINKABLE,
        may_fix_print_jobs=printer and request.status in OPEN,
        may_correct_usage=printer,
        collection=_collection(caller, request),
        may_change_collection=may_put_requests_in(caller, request),
    )
