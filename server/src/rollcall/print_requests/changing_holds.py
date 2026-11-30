"""Changing a request's holds by hand: a choice's grams, and adding, changing and removing
holds.

For Editors and Admins, signed in or by machine token; each change records which
(ADR-0028). Each change names the status the caller saw the request in, and is refused STALE when it
has moved on, FORBIDDEN when the request isn't Approved, Waiting on Filament or Queued, or
is Approved and the caller is an Editor, and then NOT_FOUND for a choice or hold that isn't
the request's. Nothing is saved when it is refused, and no email is sent. The retry the
change sets off as it commits only checks the request again; it holds no more for it.
"""

from collections.abc import Callable
from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.db.request_models import PrintRequest
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests import holds_by_hand
from rollcall.print_requests.access import EDITORS_NOT_NOW, may_change_holds
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.pipeline import HOLDING
from rollcall.print_requests.refused import Refused
from rollcall.print_requests.views import RequestDetail
from rollcall.services.made_by import MadeBy


class ChangingHolds(Core):
    def set_grams(
        self,
        caller: Principal,
        request_id: int,
        choice_id: int,
        *,
        seen: RequestStatus,
        grams: int,
    ) -> RequestDetail:
        """Give a filament choice new grams, releasing its holds and holding them again."""
        return self._change_holds(
            caller,
            request_id,
            seen,
            lambda session, found, by, now: holds_by_hand.set_grams(
                session,
                found,
                choice_id,
                expected=seen,
                grams=grams,
                by=by,
                now=now,
            ),
        )

    def add_hold(
        self,
        caller: Principal,
        request_id: int,
        choice_id: int,
        *,
        seen: RequestStatus,
        spool_id: int,
        grams: int,
    ) -> RequestDetail:
        """Hold grams of a Sealed or Open spool, of any product, for a filament choice: no
        more than the spool has available."""
        return self._change_holds(
            caller,
            request_id,
            seen,
            lambda session, found, by, now: holds_by_hand.add_hold(
                session,
                found,
                choice_id,
                expected=seen,
                spool_id=spool_id,
                grams=grams,
                by=by,
                now=now,
            ),
        )

    def change_hold(
        self,
        caller: Principal,
        request_id: int,
        hold_id: int,
        *,
        seen: RequestStatus,
        spool_id: int,
        grams: int,
    ) -> RequestDetail:
        """Replace a hold with grams of a spool, the same one or another, releasing it."""
        return self._change_holds(
            caller,
            request_id,
            seen,
            lambda session, found, by, now: holds_by_hand.change_hold(
                session,
                found,
                hold_id,
                expected=seen,
                spool_id=spool_id,
                grams=grams,
                by=by,
                now=now,
            ),
        )

    def remove_hold(
        self, caller: Principal, request_id: int, hold_id: int, *, seen: RequestStatus
    ) -> RequestDetail:
        """Release a hold."""
        return self._change_holds(
            caller,
            request_id,
            seen,
            lambda session, found, by, now: holds_by_hand.remove_hold(
                session,
                found,
                hold_id,
                expected=seen,
                by=by,
                now=now,
            ),
        )

    def _change_holds(
        self,
        caller: Principal,
        request_id: int,
        seen: RequestStatus,
        change: Callable[[Session, PrintRequest, MadeBy, datetime], None],
    ) -> RequestDetail:
        """Check the caller may change the request's holds, make the change with the session,
        the request, who makes it (the user or machine token) and now, and save it. A request
        still as the caller saw it, whose holds can change but not by them (an Editor's
        Approved request), is refused before the change's own checks."""
        self.check(caller, Gate.HOLDS)
        found = self._find(caller, request_id)
        changeable = found.status == seen and found.status in HOLDING
        if changeable and not may_change_holds(caller, found):
            raise Refused.forbidden(EDITORS_NOT_NOW)
        change(self._session, found, MadeBy.of(caller), self._parts.clock.now())
        return self._saved(caller, found)
