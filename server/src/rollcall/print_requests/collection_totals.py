"""A collection's totals (#420): the grams used and filament cost of the print jobs put in it
directly and of its requests' print jobs, every attempt and failed jobs included. Worked out
live from each print job's cost, as a request's cost is (ADR-0029); a print job still running
has none yet and adds nothing.

Totals add up over several collections, for the Collections page's label filter."""

from collections.abc import Collection as Many
from dataclasses import dataclass, field

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.request_models import (
    Collection,
    CollectionPrintJob,
    PrintRequest,
    RequestPrintJob,
)
from rollcall.services.filament_cost import Tally
from rollcall.services.job_costs import job_costs


@dataclass
class JobTotals:
    """Print jobs' grams used and filament cost added up."""

    grams: float = 0.0
    # Some of it is on a spool not yet Empty, so it may change: shown as "about".
    provisional: bool = False
    # The cost of the grams on priced spools, in minor units of the currency setting.
    known_minor: float = 0.0
    # Print jobs with grams on a spool with no price: the known cost is "at least" this.
    unpriced_jobs: int = 0

    def add_job(self, cost: Tally) -> None:
        self.grams += cost.grams
        self.provisional = self.provisional or cost.provisional
        self.known_minor += cost.known_minor
        if cost.unpriced_grams > 0:
            self.unpriced_jobs += 1

    def merge(self, other: "JobTotals") -> None:
        self.grams += other.grams
        self.provisional = self.provisional or other.provisional
        self.known_minor += other.known_minor
        self.unpriced_jobs += other.unpriced_jobs


@dataclass
class CollectionTotals:
    # The print jobs put in directly, such as test prints.
    direct: JobTotals = field(default_factory=JobTotals)
    # The print jobs of the requests in it.
    requests: JobTotals = field(default_factory=JobTotals)

    @property
    def total(self) -> JobTotals:
        found = JobTotals()
        found.merge(self.direct)
        found.merge(self.requests)
        return found

    def merge(self, other: "CollectionTotals") -> None:
        self.direct.merge(other.direct)
        self.requests.merge(other.requests)


def totals_of(session: Session, collections: Many[Collection]) -> CollectionTotals:
    """The totals of the collections together."""
    ids = [c.id for c in collections]
    if not ids:
        return CollectionTotals()
    direct = session.scalars(
        select(CollectionPrintJob.print_job_id).where(CollectionPrintJob.collection_id.in_(ids))
    ).all()
    of_requests = session.scalars(
        select(RequestPrintJob.print_job_id)
        .join(PrintRequest, PrintRequest.id == RequestPrintJob.request_id)
        .where(PrintRequest.collection_id.in_(ids))
    ).all()
    costs = job_costs(session, [*direct, *of_requests])
    found = CollectionTotals()
    for part, job_ids in ((found.direct, direct), (found.requests, of_requests)):
        for job_id in job_ids:
            cost = costs.get(job_id)
            if cost is not None:
                part.add_job(cost)
    return found
