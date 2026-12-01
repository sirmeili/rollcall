"""add product almost_gone_pct

Revision ID: a7c3e95d10f4
Revises: 3025242411e7
Create Date: 2026-12-01 12:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

revision: str = "a7c3e95d10f4"
down_revision: str | None = "3025242411e7"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


# In place, not batch mode: copying product would break the foreign keys pointing at it.
def upgrade() -> None:
    op.add_column(
        "product", sa.Column("almost_gone_pct", sa.Integer(), server_default="5", nullable=False)
    )


def downgrade() -> None:
    op.drop_column("product", "almost_gone_pct")
