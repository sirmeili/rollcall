"""Print jobs' tables (Inventory, the printer side). A print job names no print request
(ADR-0014). Its live state (progress, layer, time left) is shown from the printer link and
never stored; only the progress it reached when it ended is kept, for its estimate. What it
used on each spool is kept on its slot (#356, ADR-0019)."""

from datetime import datetime

from sqlalchemy import ForeignKey, String, UniqueConstraint, false
from sqlalchemy.orm import Mapped, mapped_column, relationship

from rollcall.db.models import Base, Spool, User
from rollcall.db.types import str_enum
from rollcall.domain.enums import PrintJobResult


class PrintJob(Base):
    """One print a printer ran, from the first report showing it running to the first
    showing it finished or failed."""

    __tablename__ = "print_job"

    id: Mapped[int] = mapped_column(primary_key=True)
    # Empty once the printer is removed; its name stays as it was.
    printer_id: Mapped[int | None] = mapped_column(
        ForeignKey("printer.id", ondelete="SET NULL"), index=True
    )
    printer_name: Mapped[str] = mapped_column(String(100))
    # The printer's task ID, new for each job: tells a new job from the same one reported again.
    task_id: Mapped[str] = mapped_column(String(64))
    # The printer's `subtask_name`.
    name: Mapped[str | None] = mapped_column(String(255))
    started_at: Mapped[datetime]
    ended_at: Mapped[datetime | None]
    # None while it runs.
    result: Mapped[PrintJobResult | None] = mapped_column(
        str_enum(PrintJobResult, "print_job_result")
    )
    # Whether a person corrected its result, or settled one whose end wasn't seen (#355).
    result_corrected: Mapped[bool] = mapped_column(default=False, server_default=false())
    # The last progress the printer reported while it ran, 0 to 100, kept when it ended;
    # None when RollCall didn't see it run to its end.
    progress_pct: Mapped[int | None]
    # Whose use it is, set by hand by an Editor or Admin, by whom and when (#378): only on a
    # job linked to no request, which is otherwise Unassigned. A linked job is always its
    # requester's, which Print Requests knows (ADR-0014).
    person_id: Mapped[int | None] = mapped_column(ForeignKey("user.id", ondelete="SET NULL"))
    person_by_id: Mapped[int | None] = mapped_column(ForeignKey("user.id", ondelete="SET NULL"))
    person_at: Mapped[datetime | None]

    person: Mapped[User | None] = relationship(foreign_keys=[person_id])
    person_by: Mapped[User | None] = relationship(foreign_keys=[person_by_id])
    slots: Mapped[list["PrintJobSlot"]] = relationship(
        back_populates="job",
        cascade="all, delete-orphan",
        order_by="(PrintJobSlot.ams_index, PrintJobSlot.tray_index)",
    )


class PrintJobSlot(Base):
    """An AMS slot a print job used (`tray_now` pointed at it while it ran), and the spool
    loaded there at the time, if the AMS knew it."""

    __tablename__ = "print_job_slot"
    __table_args__ = (UniqueConstraint("print_job_id", "ams_index", "tray_index"),)

    id: Mapped[int] = mapped_column(primary_key=True)
    print_job_id: Mapped[int] = mapped_column(
        ForeignKey("print_job.id", ondelete="CASCADE"), index=True
    )
    ams_index: Mapped[int]
    tray_index: Mapped[int]
    spool_id: Mapped[int | None] = mapped_column(
        ForeignKey("spool.id", ondelete="SET NULL"), index=True
    )
    # What the job used on that spool (`services/job_usage.py`). The AMS's remaining % when
    # the job first used the slot, while it runs.
    start_pct: Mapped[int | None]
    # Start % minus end % times net weight, as measured: it can be 0 or negative. None
    # when the AMS didn't report a remaining % for the spool at both ends.
    ams_g: Mapped[int | None]
    # The job's share of its request's holds on the spool's product; None when unlinked.
    estimate_g: Mapped[int | None]
    # Set by hand by an Editor or Admin, by whom and when; it replaces the others.
    admin_g: Mapped[int | None]
    admin_by_id: Mapped[int | None] = mapped_column(ForeignKey("user.id", ondelete="SET NULL"))
    admin_at: Mapped[datetime | None]
    # The grams this job has taken off the spool's grams left: only on a spool the AMS
    # doesn't measure.
    applied_g: Mapped[int] = mapped_column(default=0, server_default="0")

    job: Mapped[PrintJob] = relationship(back_populates="slots")
    spool: Mapped[Spool | None] = relationship()
    admin_by: Mapped[User | None] = relationship()
