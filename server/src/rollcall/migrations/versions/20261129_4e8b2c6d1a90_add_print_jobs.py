"""add print jobs

Each print job a printer runs, with the AMS slots it used (#352). A job keeps its
printer's name, and its link to the printer becomes empty when the printer is removed.

Revision ID: 4e8b2c6d1a90
Revises: c7a1d5e3f902
Create Date: 2026-11-29 12:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "4e8b2c6d1a90"
down_revision: str | None = "c7a1d5e3f902"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    op.create_table(
        "print_job",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("printer_id", sa.Integer(), nullable=True),
        sa.Column("printer_name", sa.String(length=100), nullable=False),
        sa.Column("task_id", sa.String(length=64), nullable=False),
        sa.Column("name", sa.String(length=255), nullable=True),
        sa.Column("started_at", rollcall.db.types.UtcDateTime(), nullable=False),
        sa.Column("ended_at", rollcall.db.types.UtcDateTime(), nullable=True),
        sa.Column(
            "result",
            sa.Enum(
                "finished",
                "failed",
                "end_not_seen",
                name="print_job_result",
                native_enum=False,
                create_constraint=True,
            ),
            nullable=True,
        ),
        sa.ForeignKeyConstraint(
            ["printer_id"],
            ["printer.id"],
            name=op.f("fk_print_job_printer_id_printer"),
            ondelete="SET NULL",
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_print_job")),
    )
    with op.batch_alter_table("print_job", schema=None) as batch_op:
        batch_op.create_index(batch_op.f("ix_print_job_printer_id"), ["printer_id"], unique=False)

    op.create_table(
        "print_job_slot",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("print_job_id", sa.Integer(), nullable=False),
        sa.Column("ams_index", sa.Integer(), nullable=False),
        sa.Column("tray_index", sa.Integer(), nullable=False),
        sa.Column("spool_id", sa.Integer(), nullable=True),
        sa.ForeignKeyConstraint(
            ["print_job_id"],
            ["print_job.id"],
            name=op.f("fk_print_job_slot_print_job_id_print_job"),
            ondelete="CASCADE",
        ),
        sa.ForeignKeyConstraint(
            ["spool_id"],
            ["spool.id"],
            name=op.f("fk_print_job_slot_spool_id_spool"),
            ondelete="SET NULL",
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_print_job_slot")),
        sa.UniqueConstraint(
            "print_job_id", "ams_index", "tray_index", name=op.f("uq_print_job_slot_print_job_id")
        ),
    )
    with op.batch_alter_table("print_job_slot", schema=None) as batch_op:
        batch_op.create_index(
            batch_op.f("ix_print_job_slot_print_job_id"), ["print_job_id"], unique=False
        )
        batch_op.create_index(batch_op.f("ix_print_job_slot_spool_id"), ["spool_id"], unique=False)


def downgrade() -> None:
    with op.batch_alter_table("print_job_slot", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_print_job_slot_spool_id"))
        batch_op.drop_index(batch_op.f("ix_print_job_slot_print_job_id"))
    op.drop_table("print_job_slot")
    with op.batch_alter_table("print_job", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_print_job_printer_id"))
    op.drop_table("print_job")
