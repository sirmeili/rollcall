"""Request and response bodies for print requests."""

from datetime import date, datetime
from typing import Annotated, Self
from uuid import UUID

from pydantic import (
    BaseModel,
    Field,
    SerializerFunctionWrapHandler,
    StringConstraints,
    model_serializer,
    model_validator,
)

from rollcall.api.schemas import Strict
from rollcall.domain.enums import (
    ChoiceKind,
    HistoryKind,
    ModelFileKind,
    ModelSource,
    PrintJobResult,
    Priority,
    RequestStatus,
    UsageSource,
)
from rollcall.print_requests.interface import (
    CHOICE_NOTE_MAX,
    JOB_COUNT_MAX,
    LINK_MAX,
    MAX_PHOTOS,
    NOTES_MAX,
    TITLE_MAX,
)
from rollcall.services.shopping_list import Stage

# More than anyone would pick; it only stops absurd input.
MAX_CHOICES = 20


class ChoiceIn(Strict):
    """Exactly one of a product or a catalog color (its OFDB UUID)."""

    product_id: int | None = None
    catalog_color: Annotated[str, StringConstraints(max_length=36)] | None = None
    note: Annotated[str, StringConstraints(max_length=CHOICE_NOTE_MAX)] = ""
    # The model filament it is assigned to, by its number in the request's model file.
    model_filament: int | None = None

    @model_validator(mode="after")
    def one_of(self) -> Self:
        if (self.product_id is None) == (self.catalog_color is None):
            raise ValueError("give a product_id or a catalog_color, not both")
        return self


class RequestIn(Strict):
    """A new request, or an edit (every field again). The rules beyond these limits are
    checked together and reported as `problems`."""

    title: Annotated[str, StringConstraints(max_length=TITLE_MAX)]
    notes: Annotated[str, StringConstraints(max_length=NOTES_MAX)] = ""
    quantity: int = 1
    needed_by: date | None = None
    priority: Priority = Priority.NORMAL
    link: Annotated[str, StringConstraints(max_length=LINK_MAX)] | None = None
    choices: Annotated[list[ChoiceIn], Field(max_length=MAX_CHOICES)]
    # A checked upload to save as the model file, replacing any it has.
    upload_id: UUID | None = None


class RequestEdit(RequestIn):
    # Take the model file off the request.
    remove_file: bool = False


class PriorityIn(Strict):
    priority: Priority


class MoveIn(Strict):
    """A move to another request status, naming the status the caller saw it in."""

    from_status: RequestStatus
    to_status: RequestStatus
    # A note, or the reason a move needs; trimmed, and checked against the move.
    note: str = ""
    # Photo uploads to save with a move that takes photos (Done).
    photo_ids: Annotated[list[UUID], Field(max_length=MAX_PHOTOS)] = []
    # Approve: the grams for each filament choice, by choice ID; checked by the move.
    grams: Annotated[dict[int, int], Field(max_length=MAX_CHOICES)] = {}


class ChoiceGramsIn(Strict):
    """A filament choice's new grams, naming the status the caller saw the request in."""

    from_status: RequestStatus
    grams: int


class HoldIn(Strict):
    """Grams of one spool to hold, naming the status the caller saw the request in."""

    from_status: RequestStatus
    spool_id: int
    grams: int


class NextToPrintIn(Strict):
    """Mark the request Next to print on a printer, naming the status the caller saw it in.
    The job count is checked by the action: 1 to 1,000, above the jobs already finished."""

    from_status: RequestStatus
    printer_id: int
    # 1 unless given.
    job_count: Annotated[int, Field(le=JOB_COUNT_MAX * 10)] | None = None


class JobCountIn(Strict):
    """The current attempt's new job count, naming the status the caller saw it in."""

    from_status: RequestStatus
    job_count: Annotated[int, Field(le=JOB_COUNT_MAX * 10)]


class PrintJobLinkIn(Strict):
    """Link a print job that belongs to no request, naming the status the caller saw the
    request in."""

    from_status: RequestStatus
    print_job_id: int


class PrintJobResultIn(Strict):
    """A print job's result, given by a person: finished or failed."""

    result: PrintJobResult


class MoveOut(BaseModel):
    """A move the caller may make now."""

    to_status: RequestStatus
    # The note is a reason, which may not be left empty.
    reason_required: bool
    # Up to 4 photos may be saved with it.
    photos: bool


class PhotosIn(Strict):
    """Photo uploads to save with a Done or Picked Up request."""

    photo_ids: Annotated[list[UUID], Field(min_length=1, max_length=MAX_PHOTOS)]


class PhotoOut(BaseModel):
    """A photo of the finished print. Its `id` names it in the photo's address."""

    id: UUID
    name: str
    uploaded_at: datetime


class PhotoUploadOut(BaseModel):
    id: UUID
    name: str


class RequesterOut(BaseModel):
    id: int
    username: str


class ModelFileOut(BaseModel):
    name: str
    size: int
    kind: ModelFileKind
    # Not on disk (say, after restoring onto a fresh volume): it can't be downloaded.
    missing: bool


class SlicerOut(BaseModel):
    name: str
    version: str | None


class PlateOut(BaseModel):
    # 1-based, as the slicer numbers it.
    number: int
    # The slicer's estimates for this plate; null when the file isn't sliced.
    seconds: int | None
    grams: int | None
    # The objects printed on it.
    objects: list[str]


class ModelFilamentOut(BaseModel):
    # Its 1-based number in the file.
    number: int
    type: str | None
    # RRGGBB.
    color: str | None
    # Its grams on each plate rounded up to a whole gram, then added up; null when the file
    # isn't sliced.
    grams: int | None
    # The in-stock products closest to its color, as the Catalog page finds similar colors,
    # closest first; worked out now, and empty with no color.
    similar: list["SimilarOut"] = []


class PartOut(BaseModel):
    name: str
    plate: int
    # The number of the model filament it prints in.
    model_filament: int


class ModelDetailsOut(BaseModel):
    """What RollCall read from a 3MF when it was uploaded."""

    # Which parser read it.
    parser_version: int
    slicer: SlicerOut | None
    # The slicer's estimates of grams and time are in the file.
    sliced: bool
    plates: list[PlateOut]
    # Only the filaments the model uses.
    model_filaments: list[ModelFilamentOut]
    # A project file's parts; a sliced file has none.
    parts: list[PartOut]
    # What couldn't be read, or isn't in the file.
    warnings: list[str]


class UploadOut(BaseModel):
    id: UUID
    name: str
    size: int
    kind: ModelFileKind
    # A 3MF's details; null for an STL. A 3MF whose model can't be read has just a warning.
    details: ModelDetailsOut | None


class SimilarOut(BaseModel):
    product_id: int
    name: str
    hex: str
    material: str
    delta_e: float
    sealed: int
    open: int
    different_material: bool


class HoldOut(BaseModel):
    """Grams held on one spool. Its `id` names it when changing holds."""

    id: int
    spool_id: int
    product_id: int
    product_name: str
    grams: int


class ShoppingStageOut(BaseModel):
    """A short choice's product's shopping list item: on the list, partly ordered (on_order
    of need spools) or ordered."""

    stage: Stage
    # Links to the product's item on the shopping list.
    product_id: int
    on_order: int
    need: int


class ChoiceOut(BaseModel):
    # Names the choice in Approve's grams.
    id: int
    kind: ChoiceKind
    note: str
    # The product's name, or the catalog color's name and line.
    name: str
    # RRGGBB, the main color first.
    hexes: list[str]
    material: str | None
    # A product's, with its Sealed and Open spool counts now.
    product_id: int | None
    sealed: int | None
    open: int | None
    # A catalog color's.
    catalog_color: str | None
    # The catalog color's own name ("Black") and its filament line ("PLA Basic").
    color_name: str | None
    line: str | None
    bambu_code: str | None
    # False: no longer in the catalog.
    in_catalog: bool
    multi_color: bool
    # Similar in-stock colors; empty for a multi-color one.
    similar: list[SimilarOut]
    # The model filament it is assigned to, by its number in model_details; null: unassigned.
    model_filament: int | None
    # For Admins only, and left out for anyone else: what Approve pre-fills, the assigned
    # model filament's grams times the quantity; null when unassigned or the file has no
    # grams for it (a project file).
    suggested_grams: int | None = None
    # Held in full, while the request is Approved, Waiting on Filament or Queued; else None.
    # The only word on holds a requester gets, and for them a Queued request is always held:
    # one left short stays Queued, and only Editors and Admins see what it is short.
    held: bool | None
    # For Editors and Admins only; None for anyone else:
    # the grams for the whole quantity, from Approve (None until then),
    grams: int | None
    # the grams not yet held, while the request is Approved, Waiting on Filament or Queued,
    short_g: int | None
    # its holds,
    holds: list[HoldOut] | None
    # and the grams not held of the product it would be held on (0 with none).
    available_g: int | None
    # While it is short, its product's shopping list item stage, for anyone who may see the
    # request; None once the item is gone or dismissed.
    shopping: ShoppingStageOut | None

    # No return annotation: one would replace the schema's properties in the OpenAPI.
    @model_serializer(mode="wrap")
    def _leave_out_unset_suggestion(self, handler: SerializerFunctionWrapHandler):
        """suggested_grams is left out unless it was given (to an Admin)."""
        data = handler(self)
        if "suggested_grams" not in self.model_fields_set:
            data.pop("suggested_grams", None)
        return data


class SwatchOut(BaseModel):
    name: str
    hexes: list[str]


class HistoryOut(BaseModel):
    kind: HistoryKind
    username: str | None
    at: datetime
    # An edit's changed fields: title, quantity, needed_by, priority, link, notes, file,
    # filament.
    fields: list[str] | None
    # A priority change's old and new priority, or a status change's old and new status.
    from_value: str | None
    to_value: str | None
    note: str | None
    # Made by RollCall itself, with no user, such as the move on after Approve.
    automatic: bool
    # The printer whose print job made an automatic move; a mark's printer is `to_value`.
    printer_name: str | None


class ProgressOut(BaseModel):
    """The current attempt's print jobs: "finished of job_count printed, failed failed"."""

    finished: int
    failed: int
    job_count: int


class SpoolUsageOut(BaseModel):
    """What a print job used on one spool: the grams that count and their source, with the
    AMS figure and the estimate side by side."""

    spool_id: int
    product_name: str
    color_rgba: str
    # The grams that count; null when unknown.
    used_g: int | None
    # ams, estimate, unknown or admin.
    source: UsageSource
    # Measured by the AMS, as measured: can be 0 or negative; null when it doesn't measure
    # the spool.
    ams_g: int | None
    # The job's share of the request's holds on the spool's product.
    estimate_g: int | None
    # Who set the grams by hand, and when.
    corrected_by: str | None
    corrected_at: datetime | None


class RequestJobOut(BaseModel):
    id: int
    name: str | None
    # The printer's name as it was when the job ran.
    printer_name: str
    started_at: datetime
    ended_at: datetime | None
    # finished, failed or end_not_seen; null while it runs.
    result: PrintJobResult | None
    # Whether a person corrected its result.
    result_corrected: bool
    # What it used on each spool (#356), by slot; null for a caller who doesn't run printing.
    usage: list[SpoolUsageOut] | None


class AttemptJobsOut(BaseModel):
    attempt: int
    # Newest first.
    jobs: list[RequestJobOut]


class MarkOut(BaseModel):
    printer_id: int
    printer_name: str


class RequestRowOut(BaseModel):
    id: int
    title: str
    quantity: int
    needed_by: date | None
    priority: Priority
    status: RequestStatus
    requester: RequesterOut
    # What it has for the model: file, link, both or notes (only).
    model: ModelSource
    choices: list[SwatchOut]
    created_at: datetime
    # While the current attempt has a print job; null otherwise.
    progress: ProgressOut | None


class RequestOut(BaseModel):
    id: int
    title: str
    notes: str
    quantity: int
    needed_by: date | None
    priority: Priority
    link: str | None
    status: RequestStatus
    requester: RequesterOut
    file: ModelFileOut | None
    # The model file's details, as the upload gave them; null with no file or an STL.
    model_details: ModelDetailsOut | None
    # Oldest first.
    photos: list[PhotoOut]
    choices: list[ChoiceOut]
    # Newest first.
    history: list[HistoryOut]
    created_at: datetime
    updated_at: datetime
    # What the caller may do to it now.
    can_edit: bool
    can_change_priority: bool
    # Add and remove photos: a signed-in Admin, while the request is Done or Picked Up.
    can_change_photos: bool
    # Change its holds: a signed-in Admin, while it is Approved, Waiting on Filament or Queued.
    can_change_holds: bool
    # The moves the caller may make, the main next step first.
    moves: list[MoveOut]
    # Which try at printing it this is: 1, plus 1 for each Reprint.
    attempt: int
    # The store Find in store searches, without a trailing slash.
    store_address: str
    # How many finished print jobs the current attempt needs before it is Done.
    job_count: int
    # While the current attempt has a print job; null otherwise.
    progress: ProgressOut | None
    # Every attempt's print jobs, the current attempt first.
    print_jobs: list[AttemptJobsOut]
    # The printers it is Next to print on: for Editors and Admins, empty for anyone else.
    next_to_print: list[MarkOut]
    # Mark it Next to print: a signed-in Editor or Admin, while it is Queued, or Waiting on
    # Filament with a print job in this attempt.
    can_mark_next_to_print: bool
    # Change its job count: a signed-in Editor or Admin, while it is being printed.
    can_change_job_count: bool
    # Link a print job to it afterwards: a signed-in Editor or Admin, while it is Queued or
    # Waiting on Filament.
    can_link_print_job: bool
    # Unlink or correct its current attempt's print jobs: a signed-in Editor or Admin, while
    # it is Queued, Waiting on Filament or Printing.
    can_fix_print_jobs: bool
    # Correct the grams its print jobs used: a signed-in Editor or Admin.
    can_correct_usage: bool


class SubmittedCountOut(BaseModel):
    submitted: int
