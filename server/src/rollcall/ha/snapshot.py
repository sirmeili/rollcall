"""What Home Assistant shows, read from the database in one go."""

from dataclasses import dataclass

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.api.print_job_requests import JobRequest, JobRequestReader
from rollcall.db.models import Printer
from rollcall.db.print_job_models import PrintJob
from rollcall.services import queries
from rollcall.services.shopping_list import duplicates
from rollcall.services.stock_snapshot import ProductState, product_states

# A request's page in the web app.
REQUEST_PATH = "/requests/{request_id}"


@dataclass(frozen=True)
class PrinterRequest:
    """A printer, and the request one of its jobs is printing right now, if any."""

    printer_id: int
    printer_name: str
    request: JobRequest | None = None
    # A link to the request in the web app, when PUBLIC_URL is set.
    url: str | None = None


@dataclass(frozen=True)
class Snapshot:
    products: tuple[ProductState, ...]
    total_sealed: int
    total_open: int
    in_review: int
    printers: tuple[PrinterRequest, ...] = ()

    @property
    def total_spools(self) -> int:
        """Spools still in hand: sealed and open, not used up."""
        return self.total_sealed + self.total_open

    @property
    def low_stock(self) -> tuple[ProductState, ...]:
        return tuple(p for p in self.products if p.low_stock)


def printer_requests(
    session: Session, job_requests: JobRequestReader, public_url: str | None
) -> tuple[PrinterRequest, ...]:
    """Every printer, with the request its running job (paused ones included) belongs to."""
    printers = session.scalars(select(Printer).order_by(Printer.id)).all()
    running = session.scalars(
        select(PrintJob)
        .where(PrintJob.result.is_(None), PrintJob.printer_id.is_not(None))
        .order_by(PrintJob.started_at, PrintJob.id)
    ).all()
    # One job runs on a printer at a time; were a stale one left open, the latest wins.
    job_of = {job.printer_id: job.id for job in running}
    linked = job_requests.linked(session, list(job_of.values()))
    found = []
    for printer in printers:
        job_id = job_of.get(printer.id)
        request = None if job_id is None else linked.get(job_id)
        url = None
        if request is not None and public_url:
            url = f"{public_url}{REQUEST_PATH.format(request_id=request.id)}"
        found.append(PrinterRequest(printer.id, printer.name, request, url))
    return tuple(found)


def take_snapshot(
    session: Session,
    job_requests: JobRequestReader | None = None,
    public_url: str | None = None,
) -> Snapshot:
    """`job_requests` is Print Requests' reader, wired in at start (ADR-0020); without it
    there are no request sensors."""
    products = product_states(session)
    # The same total as the Review page's badge, possible duplicates included.
    in_review = (
        len(queries.flagged_events(session))
        + len(queries.unidentified_tags(session))
        + len(queries.likely_empty(session))
        + len(duplicates.open_duplicates(session))
    )
    return Snapshot(
        products,
        total_sealed=sum(p.sealed for p in products),
        total_open=sum(p.open for p in products),
        in_review=in_review,
        printers=()
        if job_requests is None
        else printer_requests(session, job_requests, public_url),
    )
