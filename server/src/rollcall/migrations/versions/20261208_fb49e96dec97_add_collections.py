"""add collections

Collections, which group print requests and print jobs (#416, ADR-0031). An owner's
collection names are unique without regard to case; deleting the owner's account leaves a
collection with no owner.

Revision ID: fb49e96dec97
Revises: c4d1a7e93b25
Create Date: 2026-12-08 23:15:37.116958
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "fb49e96dec97"
down_revision: str | None = "c4d1a7e93b25"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    op.create_table(
        "collection",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("name", sa.String(length=100), nullable=False),
        sa.Column("description", sa.String(length=2000), server_default="", nullable=False),
        sa.Column("owner_id", sa.Integer(), nullable=True),
        sa.Column("created_at", rollcall.db.types.UtcDateTime(), nullable=False),
        sa.Column("renamed_at", rollcall.db.types.UtcDateTime(), nullable=True),
        sa.ForeignKeyConstraint(
            ["owner_id"], ["user.id"], name=op.f("fk_collection_owner_id_user"), ondelete="SET NULL"
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_collection")),
    )
    with op.batch_alter_table("collection", schema=None) as batch_op:
        batch_op.create_index(batch_op.f("ix_collection_owner_id"), ["owner_id"], unique=False)
    op.create_index(
        "uq_collection_owner_name",
        "collection",
        ["owner_id", sa.text("lower(name)")],
        unique=True,
    )


def downgrade() -> None:
    op.drop_index("uq_collection_owner_name", table_name="collection")
    with op.batch_alter_table("collection", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_collection_owner_id"))

    op.drop_table("collection")
