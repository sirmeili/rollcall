"""The checks that run before a request's body is read: one gate for each kind of action.

A caller who fails a gate is refused before anything they sent is looked at. Each action asks
its gate again, then its own rules: whether the caller sees the request, owns it, and its
status.
"""

from collections.abc import Callable
from enum import Enum
from typing import Literal

from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.domain.enums import Role
from rollcall.print_requests import photos
from rollcall.print_requests.access import (
    acts_for_staff,
    is_admin,
    may_collect,
    may_open_requests,
    runs_printing,
)
from rollcall.print_requests.pipeline import NOT_YOURS_TO_MOVE
from rollcall.print_requests.service import NOT_A_REQUESTER

NO_ACCESS = "requires Requester or the editor role"
HOLDS_EDITORS_ONLY = "Only an Editor or Admin changes holds."
NO_SCANNERS = "scanners cannot use this endpoint"
NOT_AN_EDITOR = f"requires the {Role.EDITOR.value} role"
NOT_A_COLLECTOR = "Collections are for signed-in Requesters, Editors and Admins."
PRINTING_EDITORS_ONLY = (
    "Only a signed-in Editor or Admin marks requests, sets job counts, and fixes and"
    " corrects print jobs."
)


class Gate(Enum):
    # May open the Requests pages: an Editor or Admin, a Requester, or anyone with requests.
    OPEN = "open"
    # Submit a request or upload a model file: a signed-in Requester.
    SUBMIT = "submit"
    # Edit a request: a signed-in user who may open the Requests pages.
    EDIT = "edit"
    # Move a request: a person who may open the Requests pages, an Editor or Admin machine
    # token, or the admin token.
    MOVE = "move"
    # Change a request's priority: an Editor.
    PRIORITY = "priority"
    # Count the Submitted requests: an Editor.
    COUNT = "count"
    # Change a request's holds: an Editor or Admin, signed in or by machine token.
    HOLDS = "holds"
    # Upload, add or remove photos: a signed-in Editor or Admin.
    PHOTOS = "photos"
    # Mark a request Next to print, set its job count, fix its print jobs (link, unlink,
    # correct a result), or correct what a print job used: a signed-in Editor or Admin.
    PRINTING = "printing"
    # Create, see and change collections (ADR-0031): a signed-in Requester, Editor or Admin.
    # Tokens of every kind are refused.
    COLLECT = "collect"


# The gates that let only signed-in people through, so a caller who passes one has a user.
PersonGate = Literal[Gate.SUBMIT, Gate.EDIT, Gate.PHOTOS, Gate.PRINTING, Gate.COLLECT]


# A check, and the refusal's message when the caller fails it.
Check = tuple[Callable[[Session, Principal], bool], str]


def _opens(session: Session, caller: Principal) -> bool:
    return may_open_requests(session, caller)


def _person(_: Session, caller: Principal) -> bool:
    return caller.user is not None


def _requester(_: Session, caller: Principal) -> bool:
    return caller.user is not None and caller.user.requester


def _mover(_: Session, caller: Principal) -> bool:
    return caller.user is not None or is_admin(caller) or acts_for_staff(caller)


def _not_a_scanner(_: Session, caller: Principal) -> bool:
    return caller.device is None


def _editor(_: Session, caller: Principal) -> bool:
    role = caller.role
    return role is not None and role.allows(Role.EDITOR)


def _acts_for_staff(_: Session, caller: Principal) -> bool:
    return acts_for_staff(caller)


def _runs_printing(_: Session, caller: Principal) -> bool:
    return runs_printing(caller)


def _collects(_: Session, caller: Principal) -> bool:
    return may_collect(caller)


_OPEN: Check = (_opens, NO_ACCESS)
_EDITOR: list[Check] = [(_not_a_scanner, NO_SCANNERS), (_editor, NOT_AN_EDITOR)]

# In order: the first a caller fails is the refusal they get. An Editor or Admin, signed in
# or by machine token, always may open the Requests pages, so HOLDS, PHOTOS and PRINTING
# refuse with their own message first.
CHECKS: dict[Gate, list[Check]] = {
    Gate.OPEN: [_OPEN],
    Gate.SUBMIT: [(_requester, NOT_A_REQUESTER)],
    Gate.EDIT: [_OPEN, (_person, NOT_A_REQUESTER)],
    Gate.MOVE: [_OPEN, (_mover, NOT_YOURS_TO_MOVE)],
    Gate.PRIORITY: _EDITOR,
    Gate.COUNT: _EDITOR,
    Gate.HOLDS: [(_acts_for_staff, HOLDS_EDITORS_ONLY), _OPEN],
    Gate.PHOTOS: [(_runs_printing, photos.EDITORS_ONLY), _OPEN],
    Gate.PRINTING: [(_runs_printing, PRINTING_EDITORS_ONLY), _OPEN],
    Gate.COLLECT: [(_collects, NOT_A_COLLECTOR)],
}


def why_not(session: Session, caller: Principal, gate: Gate) -> str | None:
    """Why the caller doesn't pass the gate, or None when they do."""
    for passes, message in CHECKS[gate]:
        if not passes(session, caller):
            return message
    return None
