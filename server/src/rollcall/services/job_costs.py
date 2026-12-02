"""Each print job's filament cost (#385): its reconciled grams used on each spool
(`grams_used.reconcile`), priced as Stats prices them (`filament_cost.Tally`).

Print Requests reads these for a request's print jobs and adds them up for the request:
Print Requests may read Inventory, never the other way (ADR-0014).
"""

from collections.abc import Collection

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.services import grams_used
from rollcall.services.filament_cost import SpoolUse, Tally


def job_costs(session: Session, job_ids: Collection[int]) -> dict[int, Tally]:
    """Each ended job's filament cost, by job ID. A job still running has none and is left
    out; an ended job that used no known spool costs nothing."""
    if not job_ids:
        return {}
    ended = session.scalars(
        select(PrintJob.id).where(PrintJob.id.in_(job_ids), PrintJob.ended_at.is_not(None))
    ).all()
    found = {job_id: Tally() for job_id in ended}
    spool_ids = set(
        session.scalars(
            select(PrintJobSlot.spool_id).where(
                PrintJobSlot.print_job_id.in_(found), PrintJobSlot.spool_id.is_not(None)
            )
        ).all()
    )
    for use in grams_used.reconcile(session, spool_ids).jobs:
        tally = found.get(use.job_id)
        if tally is not None:
            spool = session.get_one(Spool, use.spool_id)
            tally.add_spool(SpoolUse(spool, use.grams, use.provisional))
    return found
