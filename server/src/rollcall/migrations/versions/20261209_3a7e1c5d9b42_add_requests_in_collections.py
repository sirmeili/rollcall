"""add requests in collections

The collection a print request is in, with when it was put in, and the request history kinds
for putting a request in a collection, moving it and taking it out, with the collections'
names then (#417).

Revision ID: 3a7e1c5d9b42
Revises: fb49e96dec97
Create Date: 2026-12-09 09:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "3a7e1c5d9b42"
down_revision: str | None = "fb49e96dec97"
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
    "next_to_print",
    "unmarked",
    "job_count_changed",
    "job_linked",
    "job_unlinked",
    "result_corrected",
)
NEW_KINDS = ("collection_added", "collection_moved", "collection_removed")
KINDS = (*KINDS_BEFORE, *NEW_KINDS)


def _enum(values: Sequence[str]) -> sa.Enum:
    return sa.Enum(*values, name="request_history_kind", native_enum=False, create_constraint=True)


def _foreign_keys_off() -> None:
    """Adding the foreign key makes batch mode copy print_request and drop the original,
    which its choices, history, photos, marks and print jobs point at. As SQLite's own recipe
    for such changes says, foreign keys go off first, outside a transaction (where the pragma
    would do nothing), and are checked once the copy has the original's name."""
    connection = op.get_bind().connection.dbapi_connection
    if connection.in_transaction:
        connection.commit()
    op.execute("PRAGMA foreign_keys = OFF")


def _foreign_keys_checked() -> None:
    broken = op.get_bind().exec_driver_sql("PRAGMA foreign_key_check").all()
    if broken:
        raise RuntimeError(f"foreign keys broken by the copy: {broken}")


def upgrade() -> None:
    _foreign_keys_off()
    with op.batch_alter_table("print_request", schema=None) as batch_op:
        batch_op.add_column(sa.Column("collection_id", sa.Integer(), nullable=True))
        batch_op.add_column(
            sa.Column("collection_put_in_at", rollcall.db.types.UtcDateTime(), nullable=True)
        )
        batch_op.create_index(
            batch_op.f("ix_print_request_collection_id"), ["collection_id"], unique=False
        )
        batch_op.create_foreign_key(
            batch_op.f("fk_print_request_collection_id_collection"),
            "collection",
            ["collection_id"],
            ["id"],
            ondelete="SET NULL",
        )
    with op.batch_alter_table("request_history", schema=None) as batch_op:
        batch_op.add_column(sa.Column("from_collection", sa.String(length=100), nullable=True))
        batch_op.add_column(sa.Column("to_collection", sa.String(length=100), nullable=True))
        batch_op.drop_constraint("request_history_kind", type_="check")
        batch_op.alter_column(
            "kind", existing_type=_enum(KINDS_BEFORE), type_=_enum(KINDS), existing_nullable=False
        )
    _foreign_keys_checked()


def downgrade() -> None:
    # Collection entries can't be kept under the narrower check.
    kinds = ", ".join(f"'{kind}'" for kind in NEW_KINDS)
    op.execute(f"DELETE FROM request_history WHERE kind IN ({kinds})")  # noqa: S608
    _foreign_keys_off()
    with op.batch_alter_table("request_history", schema=None) as batch_op:
        batch_op.drop_constraint("request_history_kind", type_="check")
        batch_op.alter_column(
            "kind", existing_type=_enum(KINDS), type_=_enum(KINDS_BEFORE), existing_nullable=False
        )
        batch_op.drop_column("to_collection")
        batch_op.drop_column("from_collection")
    with op.batch_alter_table("print_request", schema=None) as batch_op:
        batch_op.drop_constraint(
            batch_op.f("fk_print_request_collection_id_collection"), type_="foreignkey"
        )
        batch_op.drop_index(batch_op.f("ix_print_request_collection_id"))
        batch_op.drop_column("collection_put_in_at")
        batch_op.drop_column("collection_id")
    _foreign_keys_checked()
