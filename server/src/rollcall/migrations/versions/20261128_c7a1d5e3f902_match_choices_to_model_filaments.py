"""match choices to model filaments

Each filament choice can be matched to one of the model file's model filaments, by its
number in the file (#309). Choices from before are unmatched.

Revision ID: c7a1d5e3f902
Revises: b2de9ef034fb
Create Date: 2026-11-28 14:00:00.000000
"""

from collections.abc import Sequence

from alembic import op

revision: str = "c7a1d5e3f902"
down_revision: str | None = "b2de9ef034fb"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    # In place, as model_details was: a nullable column needs no table copy.
    op.execute("ALTER TABLE filament_choice ADD COLUMN model_filament INTEGER")


def downgrade() -> None:
    op.execute("ALTER TABLE filament_choice DROP COLUMN model_filament")
