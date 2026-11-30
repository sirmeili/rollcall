"""Print jobs' tables (Inventory, the printer side). A print job names no print request
(ADR-0014). Its live state (progress, layer, time left) is shown from the printer link and
never stored."""

from datetime import datetime

from sqlalchemy import ForeignKey, String, UniqueConstraint, false
from sqlalchemy.orm import Mapped, mapped_column, relationship

from rollcall.db.models import Base, Spool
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

    job: Mapped[PrintJob] = relationship(back_populates="slots")
    spool: Mapped[Spool | None] = relationship()
