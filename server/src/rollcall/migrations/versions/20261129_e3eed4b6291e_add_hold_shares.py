"""add hold shares

Each request hold's share, the grams a finished print job takes off it, and what each
finished job took off its request's holds (#354).

Revision ID: e3eed4b6291e
Revises: d67db31efb78
Create Date: 2026-11-29 21:29:07.764255
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

revision: str = "e3eed4b6291e"
down_revision: str | None = "d67db31efb78"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    op.create_table(
        "hold_share",
        sa.Column("hold_id", sa.Integer(), nullable=False),
        sa.Column("grams", sa.Integer(), nullable=False),
        sa.ForeignKeyConstraint(
            ["hold_id"], ["spool_hold.id"], name=op.f("fk_hold_share_hold_id_spool_hold")
        ),
        sa.PrimaryKeyConstraint("hold_id", name=op.f("pk_hold_share")),
    )
    op.create_table(
        "taken_share",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("request_print_job_id", sa.Integer(), nullable=False),
        sa.Column("hold_id", sa.Integer(), nullable=False),
        sa.Column("grams", sa.Integer(), nullable=False),
        sa.ForeignKeyConstraint(
            ["hold_id"], ["spool_hold.id"], name=op.f("fk_taken_share_hold_id_spool_hold")
        ),
        sa.ForeignKeyConstraint(
            ["request_print_job_id"],
            ["request_print_job.id"],
            name=op.f("fk_taken_share_request_print_job_id_request_print_job"),
            ondelete="CASCADE",
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_taken_share")),
    )
    with op.batch_alter_table("taken_share", schema=None) as batch_op:
        batch_op.create_index(batch_op.f("ix_taken_share_hold_id"), ["hold_id"], unique=False)
        batch_op.create_index(
            batch_op.f("ix_taken_share_request_print_job_id"),
            ["request_print_job_id"],
            unique=False,
        )


def downgrade() -> None:
    with op.batch_alter_table("taken_share", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_taken_share_request_print_job_id"))
        batch_op.drop_index(batch_op.f("ix_taken_share_hold_id"))

    op.drop_table("taken_share")
    op.drop_table("hold_share")
