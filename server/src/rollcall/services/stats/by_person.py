"""Each person's use (#383): grams used and filament cost over the range, per person.

A print job linked to a print request is its requester's, whatever person was set on it
before it was linked; one put in a collection directly is the collection owner's, or
Unassigned when it has none (#419). Any other job is the person set on it by hand, else
Unassigned, which also takes what an Empty spool held that no job accounts for (ADR-0029).
The request and collection links live in Print Requests, so whose each job is comes through
the `JobRequesters` hook (ADR-0020).

Users are most used first, then by username; Unassigned comes last. Users with no use in the
range, and Unassigned with none, are left out.
"""

from collections import defaultdict
from dataclasses import dataclass, field

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.services.filament_cost import SpoolUse, Tally
from rollcall.services.job_requests import JobRequesters


@dataclass(frozen=True)
class PersonUse:
    """A user's use, or Unassigned's when `user` is None."""

    user: User | None
    used: Tally = field(default_factory=Tally)


class ByPerson:
    """Adds up each use by the job it was on (None: Unassigned use from reconciliation)."""

    def __init__(self, session: Session, requesters: JobRequesters) -> None:
        self._session = session
        self._requesters = requesters
        self._jobs: dict[int | None, Tally] = defaultdict(Tally)
        # The person set on each job by hand, by job ID.
        self._set_by_hand: dict[int, int | None] = {}

    def add(self, job_id: int | None, person_id: int | None, use: SpoolUse) -> None:
        """Add a use on job `job_id` (None: Unassigned use), whose person set by hand is
        `person_id`."""
        self._jobs[job_id].add_spool(use)
        if job_id is not None:
            self._set_by_hand[job_id] = person_id

    def result(self) -> list[PersonUse]:
        job_ids = [i for i in self._jobs if i is not None]
        linked = self._requesters(self._session, job_ids)
        people: dict[int | None, Tally] = defaultdict(Tally)
        for job_id, used in self._jobs.items():
            people[self._person(job_id, linked)].merge(used)
        users = {
            user.id: user
            for user in self._session.scalars(
                select(User).where(User.id.in_([i for i in people if i is not None]))
            )
        }
        found = sorted(
            (PersonUse(users[i], used) for i, used in people.items() if i is not None),
            key=lambda p: (-p.used.grams, p.user.username if p.user else ""),
        )
        if None in people:
            found.append(PersonUse(None, people[None]))
        return [p for p in found if p.used.grams > 0]

    def _person(self, job_id: int | None, linked: dict[int, int | None]) -> int | None:
        """Whose use the job is: its requester's or its collection owner's, else its person
        set by hand, else Unassigned (None)."""
        if job_id is None:
            return None
        if job_id in linked:
            return linked[job_id]
        return self._set_by_hand[job_id]
