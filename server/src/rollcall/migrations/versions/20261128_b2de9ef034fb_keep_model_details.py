"""keep model details

A 3MF's details, read when it is uploaded, are kept on the upload and then on the request
saved with it (#307). Requests and uploads from before have none.

Revision ID: b2de9ef034fb
Revises: e41f7a2c9b63
Create Date: 2026-11-28 12:00:00.000000
"""

from collections.abc import Sequence

from alembic import op

revision: str = "b2de9ef034fb"
down_revision: str | None = "e41f7a2c9b63"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    # In place: a batch copy of print_request would drop the original, which foreign keys
    # refuse.
    op.execute("ALTER TABLE request_upload ADD COLUMN model_details JSON")
    op.execute("ALTER TABLE print_request ADD COLUMN model_details JSON")


def downgrade() -> None:
    op.execute("ALTER TABLE print_request DROP COLUMN model_details")
    op.execute("ALTER TABLE request_upload DROP COLUMN model_details")
