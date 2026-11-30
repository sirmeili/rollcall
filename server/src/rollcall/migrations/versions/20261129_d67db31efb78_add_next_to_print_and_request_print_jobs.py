"""add next to print and request print jobs

Next to print marks (one per printer, cleared with the printer), each request's job count
for its current attempt, the print jobs that belong to a request and in which attempt, the
printer named on an automatic move it made, and the history kinds for marking and job count
changes (#353).

Revision ID: d67db31efb78
Revises: 4e8b2c6d1a90
Create Date: 2026-11-29 20:12:51.984380
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "d67db31efb78"
down_revision: str | None = "4e8b2c6d1a90"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


KINDS_BEFORE = (
    "submitted",
    "edited",
    "priority_changed",
    "status_changed",
    "photo_added",
    "photo_removed",
    "holds_changed",
)
KINDS = (*KINDS_BEFORE, "next_to_print", "unmarked", "job_count_changed")


def _enum(values: Sequence[str]) -> sa.Enum:
    return sa.Enum(*values, name="request_history_kind", native_enum=False, create_constraint=True)


def _history(before: Sequence[str], after: Sequence[str], *, add_printer: bool) -> None:
    """Nothing points at request_history, so batch mode can copy it with foreign keys on."""
    with op.batch_alter_table("request_history", schema=None) as batch_op:
        batch_op.drop_constraint("request_history_kind", type_="check")
        batch_op.alter_column(
            "kind", existing_type=_enum(before), type_=_enum(after), existing_nullable=False
        )
        if add_printer:
            batch_op.add_column(sa.Column("printer_name", sa.String(length=100), nullable=True))
        else:
            batch_op.drop_column("printer_name")


def upgrade() -> None:
    op.create_table(
        "next_to_print",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("printer_id", sa.Integer(), nullable=False),
        sa.Column("request_id", sa.Integer(), nullable=False),
        sa.Column("printer_name", sa.String(length=100), nullable=False),
        sa.Column("marked_at", rollcall.db.types.UtcDateTime(), nullable=False),
        sa.ForeignKeyConstraint(
            ["printer_id"],
            ["printer.id"],
            name=op.f("fk_next_to_print_printer_id_printer"),
            ondelete="CASCADE",
        ),
        sa.ForeignKeyConstraint(
            ["request_id"],
            ["print_request.id"],
            name=op.f("fk_next_to_print_request_id_print_request"),
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_next_to_print")),
        sa.UniqueConstraint("printer_id", name=op.f("uq_next_to_print_printer_id")),
    )
    with op.batch_alter_table("next_to_print", schema=None) as batch_op:
        batch_op.create_index(
            batch_op.f("ix_next_to_print_request_id"), ["request_id"], unique=False
        )

    op.create_table(
        "request_print_job",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("print_job_id", sa.Integer(), nullable=False),
        sa.Column("request_id", sa.Integer(), nullable=False),
        sa.Column("attempt", sa.Integer(), nullable=False),
        sa.ForeignKeyConstraint(
            ["print_job_id"],
            ["print_job.id"],
            name=op.f("fk_request_print_job_print_job_id_print_job"),
            ondelete="CASCADE",
        ),
        sa.ForeignKeyConstraint(
            ["request_id"],
            ["print_request.id"],
            name=op.f("fk_request_print_job_request_id_print_request"),
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_request_print_job")),
        sa.UniqueConstraint("print_job_id", name=op.f("uq_request_print_job_print_job_id")),
    )
    with op.batch_alter_table("request_print_job", schema=None) as batch_op:
        batch_op.create_index(
            batch_op.f("ix_request_print_job_request_id"), ["request_id"], unique=False
        )

    # Plain ALTER TABLE: other tables point at print_request, so it isn't copied.
    op.add_column(
        "print_request", sa.Column("job_count", sa.Integer(), server_default="1", nullable=False)
    )
    _history(KINDS_BEFORE, KINDS, add_printer=True)


def downgrade() -> None:
    # Marking and job count entries can't be kept under the narrower check.
    op.execute(
        "DELETE FROM request_history WHERE kind IN ('next_to_print', 'unmarked', "
        "'job_count_changed')"
    )
    _history(KINDS, KINDS_BEFORE, add_printer=False)
    op.drop_column("print_request", "job_count")
    with op.batch_alter_table("request_print_job", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_request_print_job_request_id"))
    op.drop_table("request_print_job")
    with op.batch_alter_table("next_to_print", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_next_to_print_request_id"))
    op.drop_table("next_to_print")
