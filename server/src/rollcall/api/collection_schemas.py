"""Request and response bodies for collections, and Print Requests' collection dataclasses
mapped onto them."""

from datetime import datetime
from typing import Annotated

from pydantic import BaseModel, Field, StringConstraints

from rollcall.api.cost_schemas import FilamentCostOut, cost_out
from rollcall.api.schemas import Strict
from rollcall.domain.enums import PrintJobResult, RequestStatus
from rollcall.print_requests.interface import (
    COLLECTION_DESCRIPTION_MAX,
    COLLECTION_NAME_MAX,
    CollectedJob,
    CollectionDetail,
    CollectionRequest,
    CollectionRow,
    CollectionTotals,
    FilteredTotals,
    JobTotals,
    Owner,
)


class CollectionIn(Strict):
    """A collection's name and description, when creating or editing it. The name is
    trimmed, and unique among its owner's collections without regard to case."""

    name: Annotated[str, StringConstraints(max_length=COLLECTION_NAME_MAX)]
    description: Annotated[str, StringConstraints(max_length=COLLECTION_DESCRIPTION_MAX)] = ""


class CollectionOwnerIn(Strict):
    owner_id: int = Field(description="The account to hand the collection to")


# Bounds on what is read at all: the label rules, with their messages, are Print Requests'.
_LABEL_SENT_MAX = 200
_LABELS_SENT_MAX = 100


class CollectionLabelsIn(Strict):
    """A collection's labels, replacing the ones it has: each trimmed, 1 to 40 characters with
    no commas, at most 20 without regard to case."""

    labels: Annotated[
        list[Annotated[str, StringConstraints(max_length=_LABEL_SENT_MAX)]],
        Field(max_length=_LABELS_SENT_MAX),
    ]


class OwnerOut(BaseModel):
    id: int
    username: str


class CollectionRowOut(BaseModel):
    id: int
    name: str
    # Null once the owner's account is deleted.
    owner: OwnerOut | None
    last_activity: datetime
    labels: list[str]


class CollectionRequestOut(BaseModel):
    id: int
    title: str
    status: RequestStatus
    # The requester's username.
    requester: str
    can_open: bool = Field(description="May open the request: its requester, Editors and Admins")
    filament_cost: FilamentCostOut | None = Field(
        description="Its print jobs' filament costs added up over every attempt; null until "
        "one has ended"
    )


class GramsUsedOut(BaseModel):
    grams: int
    provisional: bool = Field(
        description='On a spool not yet Empty, so it may change: shown as "about"'
    )


class CollectedJobOut(BaseModel):
    """A print job put in the collection directly, such as a test print."""

    id: int
    printer_name: str = Field(description="The printer's name as it was")
    name: str | None
    started_at: datetime
    ended_at: datetime | None
    result: PrintJobResult | None
    grams_used: GramsUsedOut | None = Field(description="Null while it runs")


class JobTotalsOut(BaseModel):
    grams: int = Field(description="Grams used")
    provisional: bool = Field(
        description='Some of it is on a spool not yet Empty, so it may change: shown as "about"'
    )
    known_minor: int = Field(
        description="The cost of the grams on priced spools, in minor units of the currency"
    )
    unpriced_jobs: int = Field(
        description='Print jobs with grams on a spool with no price: the cost is "at least"'
    )


class CollectionTotalsOut(BaseModel):
    """Grams used and filament cost, every attempt of each request and failed print jobs
    included."""

    direct: JobTotalsOut = Field(description="The print jobs put in directly")
    requests: JobTotalsOut = Field(description="Its requests' print jobs")
    total: JobTotalsOut


class OwnerTotalsOut(BaseModel):
    owner: OwnerOut | None = Field(description="Null for collections with no owner")
    totals: CollectionTotalsOut


class FilteredTotalsOut(BaseModel):
    """The Collections page's totals over the collections that match its filters."""

    totals: CollectionTotalsOut
    owners: list[OwnerTotalsOut] = Field(
        description="For everyone, each owner's, by username, collections with no owner "
        "last; otherwise empty"
    )


class CollectionOut(BaseModel):
    id: int
    name: str
    description: str
    owner: OwnerOut | None
    created_at: datetime
    last_activity: datetime
    can_edit: bool = Field(description="May rename it, edit its description and delete it")
    can_change_owner: bool = Field(description="May hand it to another owner")
    # Its requests, the last put in first.
    requests: list[CollectionRequestOut]
    print_jobs: list[CollectedJobOut] = Field(
        description="The print jobs put in it directly, newest first"
    )
    totals: CollectionTotalsOut
    labels: list[str] = Field(description="Its labels, in alphabetical order")


def _owner_out(owner: Owner | None) -> OwnerOut | None:
    return OwnerOut(id=owner.id, username=owner.username) if owner is not None else None


def collection_row_out(row: CollectionRow) -> CollectionRowOut:
    return CollectionRowOut(
        id=row.id,
        name=row.name,
        owner=_owner_out(row.owner),
        last_activity=row.last_activity,
        labels=list(row.labels),
    )


def collection_out(detail: CollectionDetail) -> CollectionOut:
    return CollectionOut(
        id=detail.id,
        name=detail.name,
        description=detail.description,
        owner=_owner_out(detail.owner),
        created_at=detail.created_at,
        last_activity=detail.last_activity,
        can_edit=detail.can_edit,
        can_change_owner=detail.can_change_owner,
        requests=[_collection_request_out(r) for r in detail.requests],
        print_jobs=[_collected_job_out(job) for job in detail.print_jobs],
        totals=collection_totals_out(detail.totals),
        labels=list(detail.labels),
    )


def _collection_request_out(request: CollectionRequest) -> CollectionRequestOut:
    return CollectionRequestOut(
        id=request.id,
        title=request.title,
        status=request.status,
        requester=request.requester,
        can_open=request.can_open,
        filament_cost=None if request.filament_cost is None else cost_out(request.filament_cost),
    )


def _collected_job_out(job: CollectedJob) -> CollectedJobOut:
    used = job.grams_used
    return CollectedJobOut(
        id=job.id,
        printer_name=job.printer_name,
        name=job.name,
        started_at=job.started_at,
        ended_at=job.ended_at,
        result=job.result,
        grams_used=GramsUsedOut(grams=used.grams, provisional=used.provisional) if used else None,
    )


def collection_totals_out(totals: CollectionTotals) -> CollectionTotalsOut:
    return CollectionTotalsOut(
        direct=_job_totals_out(totals.direct),
        requests=_job_totals_out(totals.requests),
        total=_job_totals_out(totals.total),
    )


def _job_totals_out(totals: JobTotals) -> JobTotalsOut:
    return JobTotalsOut(
        grams=round(totals.grams),
        provisional=totals.provisional,
        known_minor=round(totals.known_minor),
        unpriced_jobs=totals.unpriced_jobs,
    )


def filtered_totals_out(found: FilteredTotals) -> FilteredTotalsOut:
    return FilteredTotalsOut(
        totals=collection_totals_out(found.totals),
        owners=[
            OwnerTotalsOut(owner=_owner_out(o.owner), totals=collection_totals_out(o.totals))
            for o in found.owners
        ],
    )
