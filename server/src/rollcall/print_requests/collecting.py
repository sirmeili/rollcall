"""Collecting: creating, seeing, editing, labelling, handing over and deleting collections
(ADR-0031).

For signed-in Requesters, Editors and Admins only; every kind of token is refused
(FORBIDDEN). A Requester sees and changes their own collections; Editors and Admins see and
change every collection, and alone hand one to another owner. A collection the caller may
not see reads as NOT_FOUND, so its existence isn't revealed. What was sent is checked by
`collections`, refused INVALID. Each change is one transaction, as every Print Requests
action is (ADR-0023).

Editors and Admins alone put a print job in a collection directly, move it or take it out
(#419); what the print job must be is checked by `collected_jobs`.
"""

from rollcall.auth import Principal
from rollcall.db.models import User
from rollcall.db.request_models import Collection
from rollcall.print_requests import (
    collected_jobs,
    collection_labels,
    collections,
    request_collections,
)
from rollcall.print_requests.access import manages_collections, may_see_collection
from rollcall.print_requests.collection_filter import (
    CollectionFilter,
    FilteredTotals,
    filtered_totals,
    matching,
)
from rollcall.print_requests.collection_views import (
    CollectionDetail,
    CollectionRow,
    detail_of,
    rows_of,
)
from rollcall.print_requests.collections import CollectionFields
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.refused import Refused
from rollcall.print_requests.views import RequestDetail

NO_SUCH_COLLECTION = "no such collection"
OWNER_EDITORS_ONLY = "Only an Editor or Admin hands a collection to another owner."
PRINT_JOBS_EDITORS_ONLY = "Only an Editor or Admin puts print jobs in collections."


class Collecting(Core):
    def collections(self, caller: Principal, wanted: CollectionFilter) -> list[CollectionRow]:
        """The caller's own collections, or every one for Editors and Admins, that match the
        filter, by last activity, newest first."""
        user = self.check(caller, Gate.COLLECT)
        found = matching(self._session, user, manages_collections(caller), wanted)
        return rows_of(self._session, found)

    def collection_totals(self, caller: Principal, wanted: CollectionFilter) -> FilteredTotals:
        """The totals of the collections the caller can see that match the filter, and for
        everyone, of each owner's."""
        user = self.check(caller, Gate.COLLECT)
        every = manages_collections(caller)
        found = matching(self._session, user, every, wanted)
        return filtered_totals(self._session, found, every, wanted)

    def collection_choices(self, caller: Principal) -> list[CollectionRow]:
        """The collections the caller may put a request in, for the picker: their own, or
        every one for Editors and Admins, by last activity, newest first."""
        user = self.check(caller, Gate.COLLECT)
        found = collections.visible(self._session, user, every=manages_collections(caller))
        return rows_of(self._session, found)

    def collection(self, caller: Principal, collection_id: int) -> CollectionDetail:
        self.check(caller, Gate.COLLECT)
        return detail_of(self._session, caller, self._collection(caller, collection_id))

    def create_collection(self, caller: Principal, fields: CollectionFields) -> CollectionDetail:
        """A new collection, the caller's."""
        user = self.check(caller, Gate.COLLECT)
        made = collections.create(self._session, user, fields, self._parts.clock.now())
        return self._saved_collection(caller, made)

    def edit_collection(
        self, caller: Principal, collection_id: int, fields: CollectionFields
    ) -> CollectionDetail:
        """Rename the collection and replace its description."""
        user = self.check(caller, Gate.COLLECT)
        found = self._collection(caller, collection_id)
        collections.edit(self._session, found, fields, user, self._parts.clock.now())
        return self._saved_collection(caller, found)

    def change_collection_owner(
        self, caller: Principal, collection_id: int, owner_id: int
    ) -> CollectionDetail:
        """Hand the collection to another account: Editors and Admins only."""
        user = self.check(caller, Gate.COLLECT)
        found = self._collection(caller, collection_id)
        if not manages_collections(caller):
            raise Refused.forbidden(OWNER_EDITORS_ONLY)
        collections.change_owner(self._session, found, owner_id, user)
        return self._saved_collection(caller, found)

    def delete_collection(self, caller: Principal, collection_id: int) -> None:
        """Delete the collection, keeping what is in it."""
        user = self.check(caller, Gate.COLLECT)
        found = self._collection(caller, collection_id)
        request_collections.take_all_out(self._session, found, user, self._parts.clock.now())
        collections.delete(self._session, found)
        self._session.commit()

    def put_request_in(
        self, caller: Principal, request_id: int, collection_id: int | None
    ) -> RequestDetail:
        """Put the request in the collection, move it there, or with None take it out: its
        requester into their own collections, Editors and Admins any request into any."""
        self.check(caller, Gate.COLLECT)
        found = self._find(caller, request_id)
        request_collections.place(
            self._session, caller, found, collection_id, self._parts.clock.now()
        )
        return self._saved(caller, found)

    def label_collection(
        self, caller: Principal, collection_id: int, labels: list[str]
    ) -> CollectionDetail:
        """Make `labels` the collection's labels: its owner, Editors and Admins. Not
        activity."""
        user = self.check(caller, Gate.COLLECT)
        found = self._collection(caller, collection_id)
        collection_labels.put(self._session, found, labels, user, manages_collections(caller))
        return self._saved_collection(caller, found)

    def collection_labels(self, caller: Principal, prefix: str) -> list[str]:
        """Type-ahead: labels on collections the caller can see that start with `prefix`."""
        user = self.check(caller, Gate.COLLECT)
        return collection_labels.offered(self._session, user, manages_collections(caller), prefix)

    def put_print_job_in(
        self, caller: Principal, collection_id: int, job_id: int
    ) -> CollectionDetail:
        """Put a print job that has ended and belongs to no request in the collection,
        moving it from any other: Editors and Admins."""
        user = self._collects_print_jobs(caller)
        found = self._collection(caller, collection_id)
        collected_jobs.put_in(self._session, found, job_id, by=user, now=self._parts.clock.now())
        return self._saved_collection(caller, found)

    def take_print_job_out(
        self, caller: Principal, collection_id: int, job_id: int
    ) -> CollectionDetail:
        """Take a print job put in the collection out of it: Editors and Admins."""
        self._collects_print_jobs(caller)
        found = self._collection(caller, collection_id)
        collected_jobs.take_out(self._session, found, job_id)
        return self._saved_collection(caller, found)

    def _collects_print_jobs(self, caller: Principal) -> User:
        user = self.check(caller, Gate.COLLECT)
        if not manages_collections(caller):
            raise Refused.forbidden(PRINT_JOBS_EDITORS_ONLY)
        return user

    def _collection(self, caller: Principal, collection_id: int) -> Collection:
        """The collection, or NOT_FOUND when there is none or the caller may not see it."""
        found = self._session.get(Collection, collection_id)
        if found is None or not may_see_collection(caller, found):
            raise Refused.not_found(NO_SUCH_COLLECTION)
        return found

    def _saved_collection(self, caller: Principal, collection: Collection) -> CollectionDetail:
        self._session.commit()
        self._session.refresh(collection)
        return detail_of(self._session, caller, collection)
