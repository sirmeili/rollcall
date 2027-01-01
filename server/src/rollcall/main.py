from collections.abc import AsyncIterator, Callable
from contextlib import ExitStack, asynccontextmanager
from functools import partial

from fastapi import FastAPI

from rollcall.app_settings.crypto import SecretBox, load_key
from rollcall.app_settings.offline import database_file
from rollcall.app_settings.store import SettingsStore
from rollcall.config import Settings
from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.schema import check_schema
from rollcall.mail.sender import MailSender
from rollcall.mail.settings import smtp_server
from rollcall.mail.smtp import SmtpSender
from rollcall.mail.transport import MailTransport
from rollcall.notifications.backup import backup_failed_sender
from rollcall.notifications.notifier import Notifier
from rollcall.push.fcm import FCM_URL
from rollcall.push.firebase import firebase
from rollcall.push.keys import vapid_keys
from rollcall.push.sender import PushSender
from rollcall.push.transport import TOKEN_URL, HttpPushTransport, PushTransport
from rollcall.services.backup import BackupScheduler


def _backups(
    settings: Settings, store: SettingsStore, on_failure: Callable[[str], None] | None = None
) -> BackupScheduler | None:
    """Start the nightly backups, if BACKUP_DIR is set and the database is a file."""
    source = database_file(settings.database_url)
    if settings.backup_dir is None or source is None:
        return None
    scheduler = BackupScheduler(source, settings.backup_dir, store.time_zone, on_failure=on_failure)
    scheduler.start()
    return scheduler


def create_app(
    settings: Settings | None = None,
    *,
    mail_transport: MailTransport | None = None,
    push_transport: PushTransport | None = None,
) -> FastAPI:
    """The nightly backups, and telling Admins when one fails. Every request is answered by the
    Rust front door (`server-rs/`), and only it asks this app anything (`front_door.py`).
    `mail_transport` replaces the SMTP sender for emails and
    `push_transport` the push services for phone notifications, in tests."""
    settings = settings or Settings()
    mail_transport = mail_transport or SmtpSender()
    push_transport = push_transport or HttpPushTransport(
        token_url=settings.test_oauth_url or TOKEN_URL
    )

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        check_schema(settings.database_url)
        engine = create_db_engine(settings.database_url)
        # Whatever has started is stopped, in reverse, when the app stops or fails to start.
        with ExitStack() as stack:
            stack.callback(engine.dispose)
            app.state.session_factory = create_session_factory(engine)
            box = SecretBox(load_key(settings.settings_key, settings.database_url))
            app.state.secret_box = box
            store = SettingsStore(settings, app.state.session_factory, box)
            app.state.settings_store = store
            mail = MailSender(mail_transport, lambda: smtp_server(store))
            app.state.mail = mail
            mail.start()
            stack.callback(mail.stop)
            app.state.vapid_keys = vapid_keys(app.state.session_factory, box)
            push_sender = PushSender(
                push_transport,
                app.state.session_factory,
                app.state.vapid_keys,
                firebase=lambda: firebase(store),
                fcm_url=settings.test_fcm_url or FCM_URL,
            )
            app.state.push = push_sender
            push_sender.start()
            stack.callback(push_sender.stop)
            # Where emails link to: PUBLIC_URL, read when each is built.
            notifier = Notifier(mail, push_sender, partial(store.text, "public_url"))
            app.state.notifier = notifier
            backup_failed = backup_failed_sender(app.state.session_factory, notifier)
            backups = _backups(settings, store, backup_failed)
            app.state.backups = backups
            if backups is not None:
                stack.callback(backups.stop)
            yield

    app = FastAPI(title="RollCall", lifespan=lifespan, openapi_url=None)
    app.state.settings = settings
    return app
