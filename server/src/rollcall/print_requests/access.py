"""Who may do what with print requests (ADR-0017).

Requester is checked apart from the role and never passes a role check. Editors and Admins
see every request and change priorities, and run the printing stage: Editors make every move
from Queued on, change holds once a request is Waiting on Filament or Queued, and add
photos, while Approve, Reject and the moves before Queued stay an Admin's. An Editor or Admin
machine token moves requests and changes holds as its role does, recorded under its name
(ADR-0028); the rest of the printing stage is a signed-in person's. Anyone else sees
only their own requests, which stay readable whatever their Requester setting. Another
user's request reads as not found, so its existence isn't revealed.
"""

from sqlalchemy import exists, select
from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.db.models import User
from rollcall.db.request_models import Collection, PrintRequest
from rollcall.domain.enums import RequestStatus, Role
from rollcall.print_requests.pipeline import HOLDING, Mover

# While a request is in one of these, Editors and Admins add and remove its photos.
PHOTO_STATUSES = frozenset({RequestStatus.DONE, RequestStatus.PICKED_UP})
# Where an Editor changes a request's holds: once it is in the printing stage. While it is
# Approved, holds are part of the Admin's decision to print it.
EDITOR_HOLDING = (RequestStatus.WAITING_ON_FILAMENT, RequestStatus.QUEUED)
EDITORS_NOT_NOW = "Editors change holds only while a request is Waiting on Filament or Queued."


def has_requests(session: Session, user: User) -> bool:
    return bool(session.scalar(select(exists().where(PrintRequest.requester_id == user.id))))


def is_admin(principal: Principal) -> bool:
    """Whether the caller acts as an Admin: a signed-in Admin, an Admin machine token or the
    admin token. Scanners have no role. Where only a person will do, check `user` too."""
    role = principal.role
    return role is not None and role.allows(Role.ADMIN)


def sees_every_request(principal: Principal) -> bool:
    role = principal.role
    return principal.device is None and role is not None and role.allows(Role.EDITOR)


def may_open_requests(session: Session, principal: Principal) -> bool:
    """The Requests page is theirs: an Editor or Admin, a Requester, or anyone who has made
    a request."""
    if sees_every_request(principal):
        return True
    user = principal.user
    return user is not None and (user.requester or has_requests(session, user))


def may_see(principal: Principal, request: PrintRequest) -> bool:
    if sees_every_request(principal):
        return True
    return principal.user is not None and request.requester_id == principal.user.id


def runs_printing(principal: Principal) -> bool:
    """Whether the caller runs the printing stage: a signed-in Editor or Admin. Tokens act
    for no one, and each change records who made it."""
    user = principal.user
    return user is not None and user.role.allows(Role.EDITOR)


def acts_for_staff(principal: Principal) -> bool:
    """Whether the caller moves requests and changes holds as an Editor or Admin: a
    signed-in Editor or Admin, or an Editor or Admin machine token, which each change records
    by name (ADR-0028). Not the admin token, which records no one."""
    if principal.user is None and principal.token is None:
        return False
    role = principal.role
    return role is not None and role.allows(Role.EDITOR)


def movers(principal: Principal, request: PrintRequest) -> set[Mover]:
    """Who the caller moves a request as: an Admin, an Editor running printing (or an Editor
    machine token), its requester, or none of these. Owning the request is what counts, not
    holding Requester (ADR-0017)."""
    found = set()
    if is_admin(principal):
        found.add(Mover.ADMIN)
    if acts_for_staff(principal):
        found.add(Mover.EDITOR)
    if principal.user is not None and request.requester_id == principal.user.id:
        found.add(Mover.REQUESTER)
    return found


def holding(principal: Principal) -> tuple[RequestStatus, ...]:
    """The statuses in which the caller changes a request's holds: Approved, Waiting on
    Filament or Queued for an Admin (or an Admin machine token), the last two for an
    Editor."""
    if acts_for_staff(principal) and is_admin(principal):
        return HOLDING
    return EDITOR_HOLDING


def may_change_holds(principal: Principal, request: PrintRequest) -> bool:
    """An Editor or Admin, signed in or by machine token, changes a request's holds by hand
    while it is in one of their `holding` statuses."""
    return acts_for_staff(principal) and request.status in holding(principal)


def may_change_photos(principal: Principal, request: PrintRequest) -> bool:
    """A signed-in Editor or Admin adds and removes photos while the request is Done or
    Picked Up. Tokens act for no one, and a photo records who uploaded it."""
    return runs_printing(principal) and request.status in PHOTO_STATUSES


def manages_collections(principal: Principal) -> bool:
    """A signed-in Editor or Admin sees, changes and hands over every collection
    (ADR-0031). Tokens act for no one."""
    return runs_printing(principal)


def may_collect(principal: Principal) -> bool:
    """Collections are for a signed-in Requester, Editor or Admin. Tokens of every kind are
    refused, the admin token included."""
    user = principal.user
    return user is not None and (user.requester or user.role.allows(Role.EDITOR))


def reads_collections(principal: Principal) -> bool:
    """Collections are for people (#414): a token of any kind, the admin token included,
    reads no collection, not even the name of the one a request is in."""
    return principal.user is not None


def owns(principal: Principal, collection: Collection) -> bool:
    user = principal.user
    return user is not None and collection.owner_id == user.id


def may_see_collection(principal: Principal, collection: Collection) -> bool:
    """Its owner, Editors and Admins see a collection whole; to anyone else it reads as not
    found."""
    return manages_collections(principal) or owns(principal, collection)


def may_put_requests_in(principal: Principal, request: PrintRequest) -> bool:
    """Who puts a request in a collection, moves it or takes it out (ADR-0031): its requester,
    into their own collections, and Editors and Admins, any request into any collection; all
    signed in. Tokens act for no one."""
    user = principal.user
    if user is None or not may_collect(principal):
        return False
    return manages_collections(principal) or user.id == request.requester_id


def may_put_in(principal: Principal, request: PrintRequest, collection: Collection) -> bool:
    """Whether the caller may put the request in that collection."""
    return may_put_requests_in(principal, request) and (
        manages_collections(principal) or owns(principal, collection)
    )


NOT_A_REQUESTER = "You can no longer submit or edit print requests."


def may_edit(request: PrintRequest, user: User | None) -> bool:
    """Only its requester edits a request, while they are still a Requester and it is Submitted."""
    return (
        user is not None
        and request.requester_id == user.id
        and user.requester
        and request.status is RequestStatus.SUBMITTED
    )
