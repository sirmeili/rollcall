"""add collection print jobs

Print jobs put in a collection directly, such as test prints (#419, ADR-0031): each in at
most one collection. Deleting the collection, or the print job, removes the link.

Revision ID: 98683ebc655a
Revises: fb49e96dec97
Create Date: 2026-12-09 01:15:35.177149
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "98683ebc655a"
down_revision: str | None = "fb49e96dec97"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    op.create_table(
        "collection_print_job",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("print_job_id", sa.Integer(), nullable=False),
        sa.Column("collection_id", sa.Integer(), nullable=False),
        sa.Column("put_in_at", rollcall.db.types.UtcDateTime(), nullable=False),
        sa.ForeignKeyConstraint(
            ["collection_id"],
            ["collection.id"],
            name=op.f("fk_collection_print_job_collection_id_collection"),
            ondelete="CASCADE",
        ),
        sa.ForeignKeyConstraint(
            ["print_job_id"],
            ["print_job.id"],
            name=op.f("fk_collection_print_job_print_job_id_print_job"),
            ondelete="CASCADE",
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_collection_print_job")),
        sa.UniqueConstraint("print_job_id", name=op.f("uq_collection_print_job_print_job_id")),
    )
    with op.batch_alter_table("collection_print_job", schema=None) as batch_op:
        batch_op.create_index(
            batch_op.f("ix_collection_print_job_collection_id"), ["collection_id"], unique=False
        )


def downgrade() -> None:
    with op.batch_alter_table("collection_print_job", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_collection_print_job_collection_id"))

    op.drop_table("collection_print_job")
