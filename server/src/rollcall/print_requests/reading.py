"""Reading print requests: a request's detail, the Requests list and the Submitted count.
Reading never writes (ADR-0023)."""

from rollcall.auth import Principal
from rollcall.db.request_models import Collection
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests import service
from rollcall.print_requests.access import may_see_collection
from rollcall.print_requests.collections import NOT_YOUR_COLLECTION
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.read import ListFilter, Tab, visible_requests
from rollcall.print_requests.refused import Refused
from rollcall.print_requests.views import RequestDetail, RequestRow, row_of

NOT_OPEN = "Filter by open statuses only."


class Reading(Core):
    def detail(self, caller: Principal, request_id: int) -> RequestDetail:
        """The request as the caller sees it; NOT_FOUND for one they may not see."""
        self.check(caller, Gate.OPEN)
        return self._detail(caller, self._find(caller, request_id))

    def list(
        self,
        caller: Principal,
        tab: Tab = Tab.ACTIVE,
        statuses: list[RequestStatus] | None = None,
        mine: bool = False,
        collection_id: int | None = None,
    ) -> list[RequestRow]:
        """Every request for Editors and Admins, otherwise the caller's own, in the tab's
        order. Editors and Admins may keep only some open statuses, or only their own. Anyone
        may keep only one collection's requests, from the collections they can see."""
        self.check(caller, Gate.OPEN)
        statuses = statuses or []
        if any(s.closed for s in statuses):
            raise Refused.invalid({"status": NOT_OPEN})
        if collection_id is not None:
            found = self._session.get(Collection, collection_id)
            if found is None or not may_see_collection(caller, found):
                raise Refused.invalid({"collection": NOT_YOUR_COLLECTION})
        wanted = ListFilter(tab=tab, statuses=statuses, mine=mine, collection_id=collection_id)
        return [row_of(item) for item in visible_requests(self._session, caller, wanted)]

    def submitted_count(self, caller: Principal) -> int:
        """The Submitted requests, for the Requests link's count."""
        self.check(caller, Gate.COUNT)
        return service.submitted_count(self._session)
