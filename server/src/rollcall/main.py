from collections.abc import AsyncIterator, Callable
from contextlib import ExitStack, asynccontextmanager
from datetime import datetime
from functools import partial

import httpx
from fastapi import FastAPI
from fastapi.exceptions import RequestValidationError

from rollcall.api import (
    activity,
    auth,
    catalog,
    collections,
    devices,
    edits,
    email_settings,
    events,
    print_jobs,
    printers,
    push,
    request_collections,
    request_files,
    request_holds,
    request_job_usage,
    request_photos,
    request_print_jobs,
    requests,
    review,
    scans,
    setup,
    shopping_list,
    shopping_suggestions,
    stats,
    stock,
    tokens,
    users,
)
from rollcall.api import settings as app_settings
from rollcall.api.errors import validation_error
from rollcall.api.limits import BodySizeLimitMiddleware
from rollcall.api.security import SecurityHeadersMiddleware
from rollcall.api.session_renewal import SessionRenewalMiddleware
from rollcall.app_settings.crypto import SecretBox, load_key
from rollcall.app_settings.offline import database_file
from rollcall.app_settings.store import SettingsStore
from rollcall.config import Settings
from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.schema import check_schema
from rollcall.db.types import utcnow
from rollcall.ha.link import HomeAssistantLink
from rollcall.mail.sender import MailSender
from rollcall.mail.settings import smtp_server
from rollcall.mail.smtp import SmtpSender
from rollcall.mail.transport import MailTransport
from rollcall.mcp_server.endpoint import MCP_PATH, McpEndpoint
from rollcall.moved_routes import describe_moved_routes
from rollcall.notifications.backup import backup_failed_sender
from rollcall.notifications.low_stock import LowStockNotifications
from rollcall.notifications.nearly_out import (
    almost_gone_notifications,
    nearly_out_notifications,
)
from rollcall.notifications.notifier import Notifier
from rollcall.poll import Poll
from rollcall.print_requests import filament_retry, holders, needs, printer_moves
from rollcall.print_requests.files import MAX_MODEL_BYTES, ModelFiles, files_dir
from rollcall.print_requests.interface import Clock, Parts
from rollcall.print_requests.job_requests import JOB_REQUESTS, requesters
from rollcall.print_requests.photos import MAX_PHOTO_BYTES, Photos
from rollcall.print_requests.refused import Refused
from rollcall.printer.manager import PrinterManager
from rollcall.push.fcm import FCM_URL
from rollcall.push.firebase import firebase
from rollcall.push.keys import vapid_keys
from rollcall.push.sender import PushSender
from rollcall.push.stale import StaleSweep
from rollcall.push.transport import TOKEN_URL, HttpPushTransport, PushTransport
from rollcall.services.backup import BackupScheduler
from rollcall.services.catalog_schedule import CatalogScheduler
from rollcall.services.catalog_sync import CatalogSyncer
from rollcall.services.cooldown import (
    TEST_EMAIL_GAP,
    TEST_PHONE_NOTIFICATION_GAP,
    Cooldown,
    Cooldowns,
)
from rollcall.services.printers import seed_printers
from rollcall.services.setup import SetupGate
from rollcall.services.stock_changes import on_change
from rollcall.services.throttle import LoginThrottle
from rollcall.webapp import default_web_dir, mount_web_app

API_PREFIX = "/api/v1"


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
    catalog_transport: httpx.BaseTransport | None = None,
    mail_transport: MailTransport | None = None,
    push_transport: PushTransport | None = None,
    poll_clock: Callable[[], datetime] = utcnow,
) -> FastAPI:
    """The server. `catalog_transport` replaces the network for catalog syncs,
    `mail_transport` the SMTP sender for emails, `push_transport` the push services for
    phone notifications and `poll_clock` the database poll's clock, in tests."""
    settings = settings or Settings()
    mail_transport = mail_transport or SmtpSender()
    push_transport = push_transport or HttpPushTransport(
        token_url=settings.test_oauth_url or TOKEN_URL
    )

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        check_schema(settings.database_url)
        engine = create_db_engine(settings.database_url)
        # Whatever has started is stopped, and the hooks unwired, in reverse, when the app
        # stops or fails to start: else the sessions' listeners keep the app in memory.
        with ExitStack() as stack:
            stack.callback(engine.dispose)
            app.state.session_factory = create_session_factory(engine)
            # Print jobs move the requests marked Next to print on their printers, then waiting
            # print requests take filament as soon as stock changes (ADR-0020). What the moves
            # notify goes to the notifier, made below.
            stack.callback(
                printer_moves.wire(
                    app.state.session_factory, lambda: getattr(app.state, "notifier", None)
                )
            )
            stack.callback(on_change(app.state.session_factory, filament_retry.retry))
            box = SecretBox(load_key(settings.settings_key, settings.database_url))
            app.state.secret_box = box
            with app.state.session_factory() as session:
                seed_printers(session, box, settings.printers)
            printer_links = PrinterManager(app.state.session_factory, box)
            app.state.printers = printer_links
            printer_links.start()
            stack.callback(printer_links.stop)
            store = SettingsStore(settings, app.state.session_factory, box)
            app.state.settings_store = store
            # Its request sensors name the requests printers are printing through this.
            home_assistant = HomeAssistantLink(
                store, app.state.session_factory, job_requests=JOB_REQUESTS
            )
            app.state.home_assistant = home_assistant
            home_assistant.start()
            stack.callback(home_assistant.stop)
            app.state.setup_gate.start(app.state.session_factory)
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
            stale_sweep = StaleSweep(app.state.session_factory)
            stale_sweep.start()
            stack.callback(stale_sweep.stop)
            # Where emails link to: PUBLIC_URL, read when each is built.
            notifier = Notifier(mail, push_sender, partial(store.text, "public_url"))
            app.state.notifier = notifier
            # Each HTTP request's PrintRequests is made with these (ADR-0023).
            app.state.print_requests = Parts(
                notifier=notifier,
                model_files=app.state.model_files,
                photos=Photos(app.state.model_files),
                settings=store,
                clock=Clock(store.time_zone),
            )
            # Always running, Home Assistant or not (ADR-0009).
            poll = Poll(
                app.state.session_factory,
                [
                    LowStockNotifications(notifier),
                    nearly_out_notifications(notifier),
                    almost_gone_notifications(notifier),
                    home_assistant.changed,
                ],
                clock=poll_clock,
            )
            app.state.poll = poll
            poll.start()
            stack.callback(poll.stop)
            catalog = CatalogSyncer(app.state.session_factory, transport=catalog_transport)
            app.state.catalog = catalog
            catalog_scheduler = CatalogScheduler(
                catalog, schedule=store.catalog_sync, time_zone=store.time_zone
            )
            catalog_scheduler.start()
            stack.callback(catalog_scheduler.stop)
            backup_failed = backup_failed_sender(app.state.session_factory, notifier)
            backups = _backups(settings, store, backup_failed)
            app.state.backups = backups
            if backups is not None:
                stack.callback(backups.stop)
            async with app.state.mcp.running():
                yield

    app = FastAPI(title="RollCall", lifespan=lifespan)
    app.state.settings = settings
    app.state.login_throttle = LoginThrottle()
    # Wrong setup codes are throttled like sign-ins, but apart from them.
    app.state.setup_throttle = LoginThrottle()
    app.state.setup_gate = SetupGate()
    app.state.test_email_cooldown = Cooldown(TEST_EMAIL_GAP)
    app.state.test_phone_notification_cooldowns = Cooldowns(TEST_PHONE_NOTIFICATION_GAP)
    app.state.model_files = ModelFiles(files_dir(settings.database_url))
    # Spool detail names the requests holding a spool through this (ADR-0020).
    app.state.holder_reader = holders.holding_requests
    # The Printer page names the requests its printers and jobs are for through this.
    app.state.job_request_reader = JOB_REQUESTS
    # Stats name whose use a print job linked to a request is through this (#383).
    app.state.job_requesters = requesters
    app.state.request_needs_reader = needs.request_needs
    app.add_exception_handler(RequestValidationError, validation_error)
    app.add_exception_handler(Refused, requests.refused)
    app.add_middleware(
        BodySizeLimitMiddleware,
        larger={
            ("POST", API_PREFIX + request_files.UPLOAD_PATH): MAX_MODEL_BYTES,
            ("POST", API_PREFIX + request_photos.PHOTO_UPLOAD_PATH): MAX_PHOTO_BYTES,
        },
    )
    app.add_middleware(SessionRenewalMiddleware)
    # Added last, so it runs first: headers go on every response, including a 413.
    app.add_middleware(SecurityHeadersMiddleware, settings=settings)
    for module in (
        auth,
        scans,
        stock,
        edits,
        activity,
        review,
        devices,
        print_jobs,
        printers,
        events,
        users,
        tokens,
        setup,
        app_settings,
        email_settings,
        push,
        catalog,
        shopping_list,
        shopping_suggestions,
        stats,
        request_files,
        request_holds,
        request_job_usage,
        request_photos,
        request_print_jobs,
        requests,
        collections,
        request_collections,
    ):
        app.include_router(module.router, prefix=API_PREFIX)
    # For agents with a machine token, always on (ADR-0027).
    app.state.mcp = McpEndpoint()
    app.add_route(
        MCP_PATH, app.state.mcp, methods=["GET", "POST", "DELETE"], include_in_schema=False
    )
    describe_moved_routes(app)
    mount_web_app(app, settings.web_dir or default_web_dir())
    return app
