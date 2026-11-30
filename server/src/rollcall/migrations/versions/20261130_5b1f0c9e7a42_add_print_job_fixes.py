"""add print job fixes

Whether a person corrected a print job's result, and the history kinds for linking a print
job afterwards, unlinking it, and correcting its result (#355).

Revision ID: 5b1f0c9e7a42
Revises: e3eed4b6291e
Create Date: 2026-11-30 09:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

revision: str = "5b1f0c9e7a42"
down_revision: str | None = "e3eed4b6291e"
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
)
NEW_KINDS = ("job_linked", "job_unlinked", "result_corrected")
KINDS = (*KINDS_BEFORE, *NEW_KINDS)


def _enum(values: Sequence[str]) -> sa.Enum:
    return sa.Enum(*values, name="request_history_kind", native_enum=False, create_constraint=True)


def _history(before: Sequence[str], after: Sequence[str]) -> None:
    """Nothing points at request_history, so batch mode can copy it with foreign keys on."""
    with op.batch_alter_table("request_history", schema=None) as batch_op:
        batch_op.drop_constraint("request_history_kind", type_="check")
        batch_op.alter_column(
            "kind", existing_type=_enum(before), type_=_enum(after), existing_nullable=False
        )


def upgrade() -> None:
    # Plain ALTER TABLE: other tables point at print_job, so it isn't copied.
    op.add_column(
        "print_job",
        sa.Column("result_corrected", sa.Boolean(), server_default=sa.false(), nullable=False),
    )
    _history(KINDS_BEFORE, KINDS)


def downgrade() -> None:
    # Linking and correcting entries can't be kept under the narrower check.
    kinds = ", ".join(f"'{kind}'" for kind in NEW_KINDS)
    op.execute(f"DELETE FROM request_history WHERE kind IN ({kinds})")  # noqa: S608
    _history(KINDS, KINDS_BEFORE)
    op.drop_column("print_job", "result_corrected")
