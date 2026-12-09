"""add collection labels

Labels on collections (#421): stored as typed and compared in lower case, each at most once
on a collection. A collection's labels go when it is deleted.

Revision ID: 3e7a1c5d9b20
Revises: 98683ebc655a
Create Date: 2026-12-09 01:30:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

revision: str = "3e7a1c5d9b20"
down_revision: str | None = "98683ebc655a"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    op.create_table(
        "collection_label",
        sa.Column("id", sa.Integer(), nullable=False),
        sa.Column("collection_id", sa.Integer(), nullable=False),
        sa.Column("label", sa.String(length=40), nullable=False),
        sa.ForeignKeyConstraint(
            ["collection_id"],
            ["collection.id"],
            name=op.f("fk_collection_label_collection_id_collection"),
            ondelete="CASCADE",
        ),
        sa.PrimaryKeyConstraint("id", name=op.f("pk_collection_label")),
    )
    with op.batch_alter_table("collection_label", schema=None) as batch_op:
        batch_op.create_index(
            batch_op.f("ix_collection_label_collection_id"), ["collection_id"], unique=False
        )
    op.create_index(
        "uq_collection_label",
        "collection_label",
        ["collection_id", sa.text("lower(label)")],
        unique=True,
    )


def downgrade() -> None:
    op.drop_index("uq_collection_label", table_name="collection_label")
    with op.batch_alter_table("collection_label", schema=None) as batch_op:
        batch_op.drop_index(batch_op.f("ix_collection_label_collection_id"))

    op.drop_table("collection_label")
