"""Collections (#416, ADR-0031): groups of print requests and print jobs, part of Print
Requests.

For signed-in Requesters, Editors and Admins only: no credentials answer 401, and scanners,
machine tokens and the admin token 403. A Requester sees and changes their own collections;
Editors and Admins every collection, and alone change one's owner and put print jobs in
directly (#419). Another's collection
answers 404 to a Requester, so its existence isn't revealed. Refusals answer as every request
route's do (`requests.refused`).
"""

from typing import Annotated

from fastapi import APIRouter, Depends, Query, Response, status
from pydantic import StringConstraints

from rollcall.api.collection_schemas import (
    CollectionIn,
    CollectionLabelsIn,
    CollectionOut,
    CollectionOwnerIn,
    CollectionRowOut,
    FilteredTotalsOut,
    collection_out,
    collection_row_out,
    filtered_totals_out,
)
from rollcall.api.requests import Requests, allowed
from rollcall.auth import Principal
from rollcall.print_requests.interface import (
    LABELS_MAX,
    CollectionFields,
    CollectionFilter,
    Gate,
)

router = APIRouter(prefix="/collections", tags=["collections"])

# Longer than any label, so a longer prefix simply matches none.
_PREFIX_MAX = 200

CollectingCaller = Annotated[Principal, Depends(allowed(Gate.COLLECT))]


def _fields(body: CollectionIn) -> CollectionFields:
    return CollectionFields(name=body.name, description=body.description)


def _filter(
    label: Annotated[
        list[Annotated[str, StringConstraints(max_length=_PREFIX_MAX)]] | None,
        Query(
            max_length=LABELS_MAX,
            description="Only collections with every one of these labels, without regard to case",
        ),
    ] = None,
    owner: Annotated[
        str,
        Query(
            pattern=r"^(me|everyone|[1-9][0-9]*)$",
            description='"me", "everyone" (every collection the caller can see) or a user\'s '
            "ID. A Requester only ever gets their own collections.",
        ),
    ] = "everyone",
) -> CollectionFilter:
    return CollectionFilter(
        labels=tuple(label or ()), owner=owner if owner in ("me", "everyone") else int(owner)
    )


Filter = Annotated[CollectionFilter, Depends(_filter)]


@router.get("", response_model=list[CollectionRowOut])
def list_collections(
    caller: CollectingCaller, requests: Requests, wanted: Filter
) -> list[CollectionRowOut]:
    """The caller's own collections, or every collection with its owner for Editors and
    Admins, that match the filters, by last activity, newest first."""
    return [collection_row_out(row) for row in requests.collections(caller, wanted)]


# Before `/{collection_id}`, which would otherwise take "totals" for an id.
@router.get("/totals", response_model=FilteredTotalsOut)
def collection_totals(
    caller: CollectingCaller, requests: Requests, wanted: Filter
) -> FilteredTotalsOut:
    """Grams used and filament cost of the collections that match the filters, as listed;
    for everyone, also each owner's."""
    return filtered_totals_out(requests.collection_totals(caller, wanted))


@router.post("", response_model=CollectionOut, status_code=status.HTTP_201_CREATED)
def create_collection(
    body: CollectionIn, caller: CollectingCaller, requests: Requests
) -> CollectionOut:
    """A new collection, owned by the caller."""
    return collection_out(requests.create_collection(caller, _fields(body)))


@router.get("/choices", response_model=list[CollectionRowOut])
def collection_choices(caller: CollectingCaller, requests: Requests) -> list[CollectionRowOut]:
    """The collections the caller may put a request in, for the request form's picker: their
    own, or every collection for Editors and Admins, by last activity, newest first."""
    return [collection_row_out(row) for row in requests.collection_choices(caller)]


# Before `/{collection_id}`, which would otherwise take "labels" for an id.
@router.get("/labels", response_model=list[str])
def collection_labels(
    caller: CollectingCaller,
    requests: Requests,
    prefix: Annotated[str, Query(max_length=_PREFIX_MAX)] = "",
) -> list[str]:
    """Type-ahead: labels on collections the caller can see that start with `prefix`,
    without regard to case, in alphabetical order."""
    return requests.collection_labels(caller, prefix)


@router.get("/{collection_id}", response_model=CollectionOut)
def read_collection(
    collection_id: int, caller: CollectingCaller, requests: Requests
) -> CollectionOut:
    return collection_out(requests.collection(caller, collection_id))


@router.patch("/{collection_id}", response_model=CollectionOut)
def edit_collection(
    collection_id: int, body: CollectionIn, caller: CollectingCaller, requests: Requests
) -> CollectionOut:
    """Rename the collection and replace its description: its owner, Editors and Admins."""
    return collection_out(requests.edit_collection(caller, collection_id, _fields(body)))


@router.put("/{collection_id}/owner", response_model=CollectionOut)
def change_collection_owner(
    collection_id: int, body: CollectionOwnerIn, caller: CollectingCaller, requests: Requests
) -> CollectionOut:
    """Hand the collection to another account that isn't disabled: Editors and Admins."""
    return collection_out(requests.change_collection_owner(caller, collection_id, body.owner_id))


@router.put("/{collection_id}/labels", response_model=CollectionOut)
def label_collection(
    collection_id: int, body: CollectionLabelsIn, caller: CollectingCaller, requests: Requests
) -> CollectionOut:
    """Replace the collection's labels: its owner, Editors and Admins."""
    return collection_out(requests.label_collection(caller, collection_id, body.labels))


@router.delete("/{collection_id}", status_code=status.HTTP_204_NO_CONTENT)
def delete_collection(collection_id: int, caller: CollectingCaller, requests: Requests) -> Response:
    """Delete the collection: its owner, Editors and Admins. What is in it is kept."""
    requests.delete_collection(caller, collection_id)
    return Response(status_code=status.HTTP_204_NO_CONTENT)


@router.put("/{collection_id}/print-jobs/{job_id}", response_model=CollectionOut)
def put_print_job_in(
    collection_id: int, job_id: int, caller: CollectingCaller, requests: Requests
) -> CollectionOut:
    """Put a print job that has ended and belongs to no request, such as a test print, in
    the collection, moving it from any other: Editors and Admins. Its person set by hand is
    cleared: it is the collection owner's use."""
    return collection_out(requests.put_print_job_in(caller, collection_id, job_id))


@router.delete("/{collection_id}/print-jobs/{job_id}", response_model=CollectionOut)
def take_print_job_out(
    collection_id: int, job_id: int, caller: CollectingCaller, requests: Requests
) -> CollectionOut:
    """Take a print job put in the collection out of it, back to Unassigned: Editors and
    Admins."""
    return collection_out(requests.take_print_job_out(caller, collection_id, job_id))
