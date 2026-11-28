"""Alembic environment.

The database URL comes from the caller (`rollcall.db.migrate`) or, when Alembic is
run from the command line, from the server settings. Batch mode lets SQLite alter tables.
"""

from alembic import context

from rollcall.config import Settings
from rollcall.db.engine import create_db_engine
from rollcall.db.models import Base

config = context.config
url = config.get_main_option("sqlalchemy.url") or Settings().database_url

engine = create_db_engine(url)
with engine.connect() as connection:
    context.configure(
        connection=connection,
        target_metadata=Base.metadata,
        render_as_batch=True,
    )
    with context.begin_transaction():
        context.run_migrations()
engine.dispose()
