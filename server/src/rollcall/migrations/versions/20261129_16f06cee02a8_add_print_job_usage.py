"""add print job usage

What each print job used on each spool (#356): the AMS figure, the estimate and a hand
figure, kept on the job's slots, with what the job took off grams left; and the progress a
job reached when it ended.

Revision ID: 16f06cee02a8
Revises: 5b1f0c9e7a42
Create Date: 2026-11-29 23:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "16f06cee02a8"
down_revision: str | None = "5b1f0c9e7a42"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    with op.batch_alter_table("print_job", schema=None) as batch_op:
        batch_op.add_column(sa.Column("progress_pct", sa.Integer(), nullable=True))
    with op.batch_alter_table("print_job_slot", schema=None) as batch_op:
        batch_op.add_column(sa.Column("start_pct", sa.Integer(), nullable=True))
        batch_op.add_column(sa.Column("ams_g", sa.Integer(), nullable=True))
        batch_op.add_column(sa.Column("estimate_g", sa.Integer(), nullable=True))
        batch_op.add_column(sa.Column("admin_g", sa.Integer(), nullable=True))
        batch_op.add_column(sa.Column("admin_by_id", sa.Integer(), nullable=True))
        batch_op.add_column(sa.Column("admin_at", rollcall.db.types.UtcDateTime(), nullable=True))
        batch_op.add_column(
            sa.Column("applied_g", sa.Integer(), server_default="0", nullable=False)
        )
        batch_op.create_foreign_key(
            batch_op.f("fk_print_job_slot_admin_by_id_user"),
            "user",
            ["admin_by_id"],
            ["id"],
            ondelete="SET NULL",
        )


def downgrade() -> None:
    with op.batch_alter_table("print_job_slot", schema=None) as batch_op:
        batch_op.drop_constraint(
            batch_op.f("fk_print_job_slot_admin_by_id_user"), type_="foreignkey"
        )
        batch_op.drop_column("applied_g")
        batch_op.drop_column("admin_at")
        batch_op.drop_column("admin_by_id")
        batch_op.drop_column("admin_g")
        batch_op.drop_column("estimate_g")
        batch_op.drop_column("ams_g")
        batch_op.drop_column("start_pct")
    with op.batch_alter_table("print_job", schema=None) as batch_op:
        batch_op.drop_column("progress_pct")
