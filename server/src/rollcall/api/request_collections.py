"""A request's collection (#417, ADR-0031): putting a request in a collection, moving it or
taking it out, after it is submitted.

For signed-in people only, as every collection route is: no credentials answer 401, and
scanners, machine tokens and the admin token 403. A Requester places their own requests,
into their own collections; Editors and Admins any request, into any collection. Another's
request answers 404 to a Requester, and a collection they may not use is refused as one
that doesn't exist. Refusals answer as every request route's do (`requests.refused`).
"""

from fastapi import APIRouter

from rollcall.api.collections import CollectingCaller
from rollcall.api.request_schemas import RequestCollectionIn, RequestOut
from rollcall.api.request_views import request_out
from rollcall.api.requests import Requests

router = APIRouter(prefix="/requests", tags=["requests"])


@router.put("/{request_id}/collection", response_model=RequestOut)
def put_request_in(
    request_id: int, body: RequestCollectionIn, caller: CollectingCaller, requests: Requests
) -> RequestOut:
    """Put the request in the collection, move it there, or with null take it out."""
    return request_out(requests.put_request_in(caller, request_id, body.collection_id))
