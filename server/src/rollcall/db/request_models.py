"""The Print Requests module's tables: print requests, their filament choices, their request
history, photos of finished prints, model files uploaded but not yet saved with a request,
Next to print marks, the print jobs that belong to a request, the shares its finished
jobs take off its holds, and collections (ADR-0031) with the print jobs put in them.

Print Requests depends on Inventory and the catalog, never the reverse (ADR-0014): these
tables refer to users and products, and nothing in Inventory refers to them. A catalog
color is kept by its OFDB UUID, as catalog links are (ADR-0016).
"""

import uuid
from datetime import date, datetime
from typing import Any

from sqlalchemy import (
    JSON,
    Boolean,
    CheckConstraint,
    Date,
    ForeignKey,
    Index,
    Integer,
    String,
    Uuid,
    false,
    func,
)
from sqlalchemy.orm import Mapped, mapped_column, relationship

from rollcall.db.models import Base, MachineToken, Printer, Product, SpoolHold, User
from rollcall.db.print_job_models import PrintJob
from rollcall.db.types import str_enum, utcnow
from rollcall.domain.enums import HistoryKind, ModelFileKind, Priority, RequestStatus

TITLE_MAX = 120
NOTES_MAX = 2000
LINK_MAX = 2000
CHOICE_NOTE_MAX = 80
FILE_NAME_MAX = 255
COLLECTION_NAME_MAX = 100
COLLECTION_DESCRIPTION_MAX = 2000
LABEL_MAX = 40
LABELS_MAX = 20


class PrintRequest(Base):
    """A Requester's ask to have something printed. Its model is a file, a link or both, or
    else its notes say where the model is.

    The model file, if any, lives in the request-files directory under `file_stored_name`,
    a random name; `file_name` is the uploader's name for it, cleaned of path parts."""

    __tablename__ = "print_request"

    id: Mapped[int] = mapped_column(primary_key=True)
    requester_id: Mapped[int] = mapped_column(ForeignKey("user.id"), index=True)
    title: Mapped[str] = mapped_column(String(TITLE_MAX))
    notes: Mapped[str] = mapped_column(String(NOTES_MAX), default="")
    quantity: Mapped[int] = mapped_column(Integer, default=1)
    needed_by: Mapped[date | None] = mapped_column(Date)
    priority: Mapped[Priority] = mapped_column(str_enum(Priority, "request_priority"))
    link: Mapped[str | None] = mapped_column(String(LINK_MAX))
    status: Mapped[RequestStatus] = mapped_column(str_enum(RequestStatus, "request_status"))
    file_stored_name: Mapped[str | None] = mapped_column(String(64))
    file_name: Mapped[str | None] = mapped_column(String(FILE_NAME_MAX))
    file_size: Mapped[int | None]
    file_sha256: Mapped[str | None] = mapped_column(String(64))
    file_kind: Mapped[ModelFileKind | None] = mapped_column(
        str_enum(ModelFileKind, "model_file_kind")
    )
    # The model file's details, read when it was uploaded (model_details.ModelDetails as
    # JSON); None for an STL, or one saved before 3MFs were read.
    model_details: Mapped[dict[str, Any] | None] = mapped_column(JSON)
    # How many finished print jobs the current attempt needs before it is Done.
    job_count: Mapped[int] = mapped_column(Integer, default=1, server_default="1")
    created_at: Mapped[datetime] = mapped_column(default=utcnow)
    updated_at: Mapped[datetime] = mapped_column(default=utcnow)
    # The collection it is in, if any (ADR-0031), and when it was put or moved in.
    collection_id: Mapped[int | None] = mapped_column(
        ForeignKey("collection.id", ondelete="SET NULL"), index=True
    )
    collection_put_in_at: Mapped[datetime | None]

    requester: Mapped[User] = relationship()
    collection: Mapped["Collection | None"] = relationship()
    choices: Mapped[list["FilamentChoice"]] = relationship(
        back_populates="request",
        cascade="all, delete-orphan",
        order_by="FilamentChoice.position",
    )
    history: Mapped[list["RequestHistory"]] = relationship(
        back_populates="request", order_by="RequestHistory.id"
    )
    photos: Mapped[list["RequestPhoto"]] = relationship(
        back_populates="request", order_by="(RequestPhoto.uploaded_at, RequestPhoto.id)"
    )
    # The printers it is Next to print on.
    marks: Mapped[list["NextToPrint"]] = relationship(
        back_populates="request",
        cascade="all, delete-orphan",
        passive_deletes=True,
        order_by="NextToPrint.printer_name",
    )
    # Its print jobs, every attempt's.
    print_jobs: Mapped[list["RequestPrintJob"]] = relationship(
        back_populates="request", order_by="RequestPrintJob.id"
    )


class FilamentChoice(Base):
    """One filament a request asks for: a product or a catalog color, never both. A catalog
    color's line, name and colors are noted when chosen, so one the catalog later drops can
    still say what it was."""

    __tablename__ = "filament_choice"
    __table_args__ = (
        CheckConstraint(
            "(product_id IS NULL) <> (catalog_uuid IS NULL)", name="product_or_catalog_color"
        ),
    )

    id: Mapped[int] = mapped_column(primary_key=True)
    request_id: Mapped[int] = mapped_column(ForeignKey("print_request.id"), index=True)
    position: Mapped[int]
    product_id: Mapped[int | None] = mapped_column(ForeignKey("product.id"))
    catalog_uuid: Mapped[str | None] = mapped_column(String(36))
    catalog_line: Mapped[str | None] = mapped_column(String(200))
    catalog_name: Mapped[str | None] = mapped_column(String(200))
    catalog_hexes: Mapped[list[str] | None] = mapped_column(JSON)
    note: Mapped[str] = mapped_column(String(CHOICE_NOTE_MAX), default="")
    # The grams for the whole quantity, held when approved; None until then.
    grams: Mapped[int | None]
    # The model filament this choice is assigned to, by its number in the request's model
    # file (model_details); None when unassigned.
    model_filament: Mapped[int | None]

    request: Mapped[PrintRequest] = relationship(back_populates="choices")
    product: Mapped[Product | None] = relationship()


class RequestHistory(Base):
    """One entry in a request's history. Entries are only ever added, never edited."""

    __tablename__ = "request_history"

    id: Mapped[int] = mapped_column(primary_key=True)
    request_id: Mapped[int] = mapped_column(ForeignKey("print_request.id"), index=True)
    kind: Mapped[HistoryKind] = mapped_column(str_enum(HistoryKind, "request_history_kind"))
    # None for the admin token or a machine token, which act for no user, and for an
    # automatic move.
    user_id: Mapped[int | None] = mapped_column(ForeignKey("user.id"))
    # The machine token that made it. Entries tokens made before #341 have neither this nor
    # a user, and aren't automatic.
    machine_token_id: Mapped[int | None] = mapped_column(ForeignKey("machine_token.id"))
    at: Mapped[datetime] = mapped_column(default=utcnow)
    # An edit's changed fields.
    fields: Mapped[list[str] | None] = mapped_column(JSON)
    # A priority change's old and new values.
    from_value: Mapped[str | None] = mapped_column(String(32))
    to_value: Mapped[str | None] = mapped_column(String(32))
    note: Mapped[str | None] = mapped_column(String(500))
    # Made by RollCall itself, with no user, such as the move on after Approve.
    automatic: Mapped[bool] = mapped_column(Boolean, default=False, server_default=false())
    # The printer whose print job made an automatic move, by its name then.
    printer_name: Mapped[str | None] = mapped_column(String(100))
    # The collection it was taken out of or moved from, and put or moved in, by their names
    # then.
    from_collection: Mapped[str | None] = mapped_column(String(COLLECTION_NAME_MAX))
    to_collection: Mapped[str | None] = mapped_column(String(COLLECTION_NAME_MAX))

    request: Mapped[PrintRequest] = relationship(back_populates="history")
    user: Mapped[User | None] = relationship()
    machine_token: Mapped[MachineToken | None] = relationship()


class RequestUpload(Base):
    """A model file uploaded by a Requester and checked, waiting to be saved with a request.
    Saving it moves its details onto the request and removes this row."""

    __tablename__ = "request_upload"

    id: Mapped[uuid.UUID] = mapped_column(Uuid, primary_key=True, default=uuid.uuid4)
    user_id: Mapped[int] = mapped_column(ForeignKey("user.id"), index=True)
    stored_name: Mapped[str] = mapped_column(String(64), unique=True)
    file_name: Mapped[str] = mapped_column(String(FILE_NAME_MAX))
    size: Mapped[int]
    sha256: Mapped[str] = mapped_column(String(64))
    kind: Mapped[ModelFileKind] = mapped_column(str_enum(ModelFileKind, "upload_file_kind"))
    # Its details, read when it was uploaded, as on the request.
    model_details: Mapped[dict[str, Any] | None] = mapped_column(JSON)
    created_at: Mapped[datetime] = mapped_column(default=utcnow)


class RequestPhoto(Base):
    """A photo of a finished print, re-encoded on upload so no metadata survives.

    Both copies live in the request-files directory under random names: the full photo,
    whose name ends in its format (`.jpg` or `.png`), and the email copy, a JPEG. A photo
    with no request is an Admin's upload waiting to be saved with one; saving it sets the
    request, and uploads never saved are removed after a day."""

    __tablename__ = "request_photo"

    id: Mapped[uuid.UUID] = mapped_column(Uuid, primary_key=True, default=uuid.uuid4)
    request_id: Mapped[int | None] = mapped_column(ForeignKey("print_request.id"), index=True)
    stored_name: Mapped[str] = mapped_column(String(64), unique=True)
    email_stored_name: Mapped[str] = mapped_column(String(64), unique=True)
    uploaded_by: Mapped[int] = mapped_column(ForeignKey("user.id"), index=True)
    uploaded_at: Mapped[datetime] = mapped_column(default=utcnow)
    file_name: Mapped[str] = mapped_column(String(FILE_NAME_MAX))

    request: Mapped[PrintRequest | None] = relationship(back_populates="photos")


class NextToPrint(Base):
    """A request marked Next to print on a printer: the next print job that starts there is
    the request's, and so are its retries. A printer has at most one; removing the printer
    removes it."""

    __tablename__ = "next_to_print"

    id: Mapped[int] = mapped_column(primary_key=True)
    printer_id: Mapped[int] = mapped_column(
        ForeignKey("printer.id", ondelete="CASCADE"), unique=True
    )
    request_id: Mapped[int] = mapped_column(ForeignKey("print_request.id"), index=True)
    # The printer's name when marked, to order a request's marks.
    printer_name: Mapped[str] = mapped_column(String(100))
    marked_at: Mapped[datetime] = mapped_column(default=utcnow)

    request: Mapped[PrintRequest] = relationship(back_populates="marks")
    printer: Mapped[Printer] = relationship()


class RequestPrintJob(Base):
    """A print job that belongs to a request, in one of its attempts. Print jobs are
    Inventory's and name no request (ADR-0014): this link is Print Requests'."""

    __tablename__ = "request_print_job"

    id: Mapped[int] = mapped_column(primary_key=True)
    print_job_id: Mapped[int] = mapped_column(
        ForeignKey("print_job.id", ondelete="CASCADE"), unique=True
    )
    request_id: Mapped[int] = mapped_column(ForeignKey("print_request.id"), index=True)
    attempt: Mapped[int]

    request: Mapped[PrintRequest] = relationship(back_populates="print_jobs")
    job: Mapped[PrintJob] = relationship()
    # What its finish took off the request's holds.
    taken: Mapped[list["TakenShare"]] = relationship(
        back_populates="link", cascade="all, delete-orphan", order_by="TakenShare.id"
    )


class HoldShare(Base):
    """The grams each finished print job takes off one of a request's holds: the hold's
    grams when the job count was set, over the jobs still to print, rounded up (#354).
    Holds are Inventory's and name no request (ADR-0014): their shares are Print Requests'."""

    __tablename__ = "hold_share"

    hold_id: Mapped[int] = mapped_column(ForeignKey("spool_hold.id"), primary_key=True)
    grams: Mapped[int]

    hold: Mapped[SpoolHold] = relationship()


class TakenShare(Base):
    """The grams a finished print job took off one of its request's holds: its share, or
    what was left of the hold (#354)."""

    __tablename__ = "taken_share"

    id: Mapped[int] = mapped_column(primary_key=True)
    request_print_job_id: Mapped[int] = mapped_column(
        ForeignKey("request_print_job.id", ondelete="CASCADE"), index=True
    )
    hold_id: Mapped[int] = mapped_column(ForeignKey("spool_hold.id"), index=True)
    grams: Mapped[int]

    link: Mapped[RequestPrintJob] = relationship(back_populates="taken")
    hold: Mapped[SpoolHold] = relationship()


class Collection(Base):
    """A named group of print requests and print jobs that belong together (ADR-0031). Its
    owner is who it belongs to, not who it is for; deleting the owner's account leaves it
    with none. A name is unique per owner without regard to case."""

    __tablename__ = "collection"

    id: Mapped[int] = mapped_column(primary_key=True)
    name: Mapped[str] = mapped_column(String(COLLECTION_NAME_MAX))
    description: Mapped[str] = mapped_column(
        String(COLLECTION_DESCRIPTION_MAX), default="", server_default=""
    )
    owner_id: Mapped[int | None] = mapped_column(
        ForeignKey("user.id", ondelete="SET NULL"), index=True
    )
    created_at: Mapped[datetime] = mapped_column(default=utcnow)
    # When it was last renamed; None until it is.
    renamed_at: Mapped[datetime | None]

    owner: Mapped[User | None] = relationship()
    # The print jobs put in it directly (#419): deleting it takes them out.
    print_jobs: Mapped[list["CollectionPrintJob"]] = relationship(
        back_populates="collection", cascade="all, delete-orphan", passive_deletes=True
    )
    # A label exists only while a collection has it, so its labels go with it.
    labels: Mapped[list["CollectionLabel"]] = relationship(
        back_populates="collection", cascade="all, delete-orphan"
    )


# One owner's collection names never differ only in case. Collections with no owner aren't
# held to it, since SQL counts no owner as different from every other.
Index(
    "uq_collection_owner_name",
    Collection.owner_id,
    func.lower(Collection.name),
    unique=True,
)


class CollectionPrintJob(Base):
    """A print job put in a collection directly, such as a test print (#419): one linked to
    no request, in at most one collection. Print jobs name no collection (ADR-0031): this
    link is Print Requests'."""

    __tablename__ = "collection_print_job"

    id: Mapped[int] = mapped_column(primary_key=True)
    print_job_id: Mapped[int] = mapped_column(
        ForeignKey("print_job.id", ondelete="CASCADE"), unique=True
    )
    collection_id: Mapped[int] = mapped_column(
        ForeignKey("collection.id", ondelete="CASCADE"), index=True
    )
    # When it was put in, or last moved: activity for the collection.
    put_in_at: Mapped[datetime] = mapped_column(default=utcnow)

    collection: Mapped[Collection] = relationship(back_populates="print_jobs")
    job: Mapped[PrintJob] = relationship()


class CollectionLabel(Base):
    """A label on a collection (#421), stored as typed for display and compared in lower
    case: a collection has each label at most once, and at most `LABELS_MAX`."""

    __tablename__ = "collection_label"

    id: Mapped[int] = mapped_column(primary_key=True)
    collection_id: Mapped[int] = mapped_column(
        ForeignKey("collection.id", ondelete="CASCADE"), index=True
    )
    label: Mapped[str] = mapped_column(String(LABEL_MAX))

    collection: Mapped[Collection] = relationship(back_populates="labels")


Index(
    "uq_collection_label",
    CollectionLabel.collection_id,
    func.lower(CollectionLabel.label),
    unique=True,
)
