"""add print job person

The person on a print job linked to no request, set by hand, with who set it and when
(#378).

Revision ID: c4d1a7e93b25
Revises: 8f1d3c6a2b57
Create Date: 2026-12-02 09:00:00.000000
"""

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

import rollcall.db.types

revision: str = "c4d1a7e93b25"
down_revision: str | None = "8f1d3c6a2b57"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def _foreign_keys_off() -> None:
    """Adding the foreign keys makes batch mode copy print_job and drop the original, which
    print job slots and request print jobs point at with ON DELETE CASCADE. As SQLite's own
    recipe for such changes says, foreign keys go off first, outside a transaction (where the
    pragma would do nothing), and are checked once the copy has the original's name."""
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
    with op.batch_alter_table("print_job", schema=None) as batch_op:
        batch_op.add_column(sa.Column("person_id", sa.Integer(), nullable=True))
        batch_op.add_column(sa.Column("person_by_id", sa.Integer(), nullable=True))
        batch_op.add_column(sa.Column("person_at", rollcall.db.types.UtcDateTime(), nullable=True))
        batch_op.create_foreign_key(
            batch_op.f("fk_print_job_person_id_user"),
            "user",
            ["person_id"],
            ["id"],
            ondelete="SET NULL",
        )
        batch_op.create_foreign_key(
            batch_op.f("fk_print_job_person_by_id_user"),
            "user",
            ["person_by_id"],
            ["id"],
            ondelete="SET NULL",
        )
    _foreign_keys_checked()


def downgrade() -> None:
    _foreign_keys_off()
    with op.batch_alter_table("print_job", schema=None) as batch_op:
        batch_op.drop_constraint(batch_op.f("fk_print_job_person_by_id_user"), type_="foreignkey")
        batch_op.drop_constraint(batch_op.f("fk_print_job_person_id_user"), type_="foreignkey")
        batch_op.drop_column("person_at")
        batch_op.drop_column("person_by_id")
        batch_op.drop_column("person_id")
    _foreign_keys_checked()
