"""add almost gone notifications

The Almost gone notification kind, and when Almost gone last notified about each spool, so
it stays quiet about the spool for 24 hours after (#321). Existing spools get none.

Revision ID: 5e2b8d41c7a9
Revises: a7c3e95d10f4
Create Date: 2026-12-01 15:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "5e2b8d41c7a9"
down_revision: str | None = "a7c3e95d10f4"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None

KINDS_BEFORE = (
    "new_request",
    "request_update",
    "new_photo",
    "low_stock",
    "suggestion",
    "nearly_out",
    "backup_failed",
)
KINDS = (
    "new_request",
    "request_update",
    "new_photo",
    "low_stock",
    "suggestion",
    "nearly_out",
    "almost_gone",
    "backup_failed",
)


def _enum(values: Sequence[str]) -> sa.Enum:
    return sa.Enum(*values, name="notification_kind", native_enum=False, create_constraint=True)


def _kinds(before: Sequence[str], after: Sequence[str]) -> None:
    """Nothing points at notification_choice, so batch mode can copy it with foreign keys
    on."""
    with op.batch_alter_table("notification_choice", schema=None) as batch_op:
        batch_op.drop_constraint("notification_kind", type_="check")
        batch_op.alter_column(
            "kind", existing_type=_enum(before), type_=_enum(after), existing_nullable=False
        )


# The spool column is added and dropped in place, not by batch mode's copy of spool, which
# the rows pointing at a spool (its events, tags and slots) would stop dropping.


def upgrade() -> None:
    _kinds(KINDS_BEFORE, KINDS)
    op.add_column(
        "spool",
        sa.Column("almost_gone_notified_at", rollcall.db.types.UtcDateTime(), nullable=True),
    )


def downgrade() -> None:
    op.drop_column("spool", "almost_gone_notified_at")
    # Almost gone choices can't be kept under the narrower check.
    op.execute("DELETE FROM notification_choice WHERE kind = 'almost_gone'")
    _kinds(KINDS, KINDS_BEFORE)
