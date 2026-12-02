"""add spool and default prices

A spool's own price and its product's default price, in minor units of the currency
setting, edited in place like grams left (#377, ADR-0019). Both start unset: no price is
known for spools and products that already exist.

Revision ID: 8f1d3c6a2b57
Revises: 5e2b8d41c7a9
Create Date: 2026-12-02 09:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

revision: str = "8f1d3c6a2b57"
down_revision: str | None = "5e2b8d41c7a9"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


# Added and dropped in place, not by batch mode's copy of the table, which the rows pointing
# at a spool or product would stop dropping.


def upgrade() -> None:
    op.add_column("product", sa.Column("default_price_minor", sa.Integer(), nullable=True))
    op.add_column("spool", sa.Column("spool_price_minor", sa.Integer(), nullable=True))


def downgrade() -> None:
    op.drop_column("spool", "spool_price_minor")
    op.drop_column("product", "default_price_minor")
