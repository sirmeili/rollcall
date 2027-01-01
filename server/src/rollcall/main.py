from collections.abc import AsyncIterator
from contextlib import ExitStack, asynccontextmanager

from fastapi import FastAPI

from rollcall.app_settings.crypto import SecretBox, load_key
from rollcall.app_settings.store import SettingsStore
from rollcall.config import Settings
from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.schema import check_schema


def create_app(settings: Settings | None = None) -> FastAPI:
    """What is left of the server: it checks every setting and the database as it starts. The
    Rust front door (`server-rs/`) does everything else, and only it asks this app anything
    (`front_door.py`)."""
    settings = settings or Settings()

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        check_schema(settings.database_url)
        engine = create_db_engine(settings.database_url)
        # Whatever has started is stopped when the app stops or fails to start.
        with ExitStack() as stack:
            stack.callback(engine.dispose)
            app.state.session_factory = create_session_factory(engine)
            box = SecretBox(load_key(settings.settings_key, settings.database_url))
            app.state.secret_box = box
            app.state.settings_store = SettingsStore(settings, app.state.session_factory, box)
            yield

    app = FastAPI(title="RollCall", lifespan=lifespan, openapi_url=None)
    app.state.settings = settings
    return app
