"""add machine token references

What a machine token writes records the token: events get a machine token reference and the
Machine token source (#340), and the other records a token's write leaves with no user get a
machine token reference too (#341). Existing rows are not backfilled, since nothing says which
token made them.

Revision ID: 3025242411e7
Revises: 16f06cee02a8
Create Date: 2026-11-30 10:22:22.270072
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

revision: str = "3025242411e7"
down_revision: str | None = "16f06cee02a8"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


SOURCES_BEFORE = ("scanner", "ui", "ams")
# The other records that store the user who made a write a machine token can make, each with
# its machine token reference (#341).
TOKEN_REFERENCES = (
    ("event", "reviewed_by_token_id"),
    ("machine_token", "created_by_token_id"),
    ("possible_duplicate", "decided_by_token_id"),
    ("setting", "updated_by_token_id"),
    ("request_history", "machine_token_id"),
    ("shopping_hand_reason", "machine_token_id"),
    ("shopping_history", "machine_token_id"),
    ("shopping_suggestion", "suggested_by_token_id"),
    ("shopping_suggestion", "decided_by_token_id"),
)
SOURCES = (*SOURCES_BEFORE, "machine_token")


def _enum(values: Sequence[str]) -> sa.Enum:
    return sa.Enum(*values, name="event_source", native_enum=False, create_constraint=True)


def _foreign_keys_off() -> None:
    """SQLite can't change a CHECK constraint in place, so batch mode copies event and drops
    the original, which an undone event's `reverted_by` points at. As SQLite's own recipe for
    such changes says, foreign keys go off first, outside a transaction (where the pragma would
    do nothing), and are checked once the copy has the original's name."""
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
    _event_upgrade()
    for table, column in TOKEN_REFERENCES:
        _add_token_reference(table, column)
    # Without a foreign key, as catalog_manual_by, so it is added and dropped in place.
    op.add_column("product", sa.Column("catalog_manual_token_id", sa.Integer(), nullable=True))
    _foreign_keys_checked()


def _event_upgrade() -> None:
    with op.batch_alter_table("event", schema=None) as batch_op:
        batch_op.add_column(sa.Column("machine_token_id", sa.Integer(), nullable=True))
        batch_op.drop_constraint("event_source", type_="check")
        batch_op.alter_column(
            "source",
            existing_type=_enum(SOURCES_BEFORE),
            type_=_enum(SOURCES),
            existing_nullable=False,
        )
        batch_op.create_foreign_key(
            batch_op.f("fk_event_machine_token_id_machine_token"),
            "machine_token",
            ["machine_token_id"],
            ["id"],
        )


def _add_token_reference(table: str, column: str) -> None:
    with op.batch_alter_table(table, schema=None) as batch_op:
        batch_op.add_column(sa.Column(column, sa.Integer(), nullable=True))
        batch_op.create_foreign_key(
            batch_op.f(f"fk_{table}_{column}_machine_token"), "machine_token", [column], ["id"]
        )


def downgrade() -> None:
    _foreign_keys_off()
    # A token's events are kept, as by hand with no user, as such events were before.
    op.execute("UPDATE event SET source = 'ui' WHERE source = 'machine_token'")
    op.drop_column("product", "catalog_manual_token_id")
    for table, column in reversed(TOKEN_REFERENCES):
        _drop_token_reference(table, column)
    _event_downgrade()
    _foreign_keys_checked()


def _drop_token_reference(table: str, column: str) -> None:
    with op.batch_alter_table(table, schema=None) as batch_op:
        batch_op.drop_constraint(
            batch_op.f(f"fk_{table}_{column}_machine_token"), type_="foreignkey"
        )
        batch_op.drop_column(column)


def _event_downgrade() -> None:
    with op.batch_alter_table("event", schema=None) as batch_op:
        batch_op.drop_constraint(
            batch_op.f("fk_event_machine_token_id_machine_token"), type_="foreignkey"
        )
        batch_op.drop_constraint("event_source", type_="check")
        batch_op.alter_column(
            "source",
            existing_type=_enum(SOURCES),
            type_=_enum(SOURCES_BEFORE),
            existing_nullable=False,
        )
        batch_op.drop_column("machine_token_id")
