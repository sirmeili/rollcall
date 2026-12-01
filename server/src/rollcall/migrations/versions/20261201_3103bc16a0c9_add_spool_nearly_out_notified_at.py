"""add spool nearly_out_notified_at

When Nearly out last notified about each spool, so it stays quiet about the spool for 24 hours
after (#318). Existing spools get none: nothing says when they last notified.

Revision ID: 3103bc16a0c9
Revises: 3025242411e7
Create Date: 2026-12-01 09:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "3103bc16a0c9"
down_revision: str | None = "3025242411e7"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


# Added and dropped in place, not by batch mode's copy of spool, which the rows pointing at
# a spool (its events, tags and slots) would stop dropping.


def upgrade() -> None:
    op.add_column(
        "spool",
        sa.Column("nearly_out_notified_at", rollcall.db.types.UtcDateTime(), nullable=True),
    )


def downgrade() -> None:
    op.drop_column("spool", "nearly_out_notified_at")
