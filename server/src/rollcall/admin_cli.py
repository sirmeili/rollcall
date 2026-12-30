"""`rc-admin`: manage web app accounts from the server's command line.

The first Admin is created here, so the app never has a default account. Passwords are
always prompted for, never passed as arguments, so they stay out of shell history.

    rc-admin create-user USERNAME [--role viewer|editor|admin] [--requester]
    rc-admin reset-password USERNAME
    rc-admin backup
    rc-admin restore --for-test BACKUPS_DIR   (test servers only, never the live server)
    rc-admin reparse-model-files
"""

import argparse
import getpass
import sys
from collections.abc import Callable, Iterator, Sequence
from contextlib import contextmanager
from pathlib import Path

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.app_settings.offline import database_file
from rollcall.config import Settings
from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.models import User
from rollcall.db.old_name import move_old_database
from rollcall.db.schema import DatabaseNotReady, prepare_schema
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role
from rollcall.print_requests.interface import ModelFiles, files_dir, reparse_model_files
from rollcall.services.accounts import (
    AccountError,
    check_password_rules,
    create_user,
    set_password,
)
from rollcall.services.backup import backup_database, prune
from rollcall.services.restore_for_test import NoBackup, restore_for_test

Prompt = Callable[[str], str]


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="rc-admin", description="Manage web app accounts.")
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("create-user", help="create an account")
    create.add_argument("username")
    create.add_argument("--role", choices=[r.value for r in Role], default=Role.ADMIN.value)
    create.add_argument("--requester", action="store_true", help="may also submit print requests")
    reset = commands.add_parser(
        "reset-password", help="set a new password and sign the user out everywhere"
    )
    reset.add_argument("username")
    commands.add_parser(
        "backup", help="back the database up to BACKUP_DIR now, like the nightly backup"
    )
    restore = commands.add_parser(
        "restore",
        help=(
            "test servers only, never the live server: replace the database with the newest"
            " backup, then remove email, Home Assistant and printer settings, printers, machine"
            " tokens and push registrations, delete devices with no history and revoke the rest"
        ),
    )
    restore.add_argument(
        "--for-test", action="store_true", required=True, help="say this is a test server"
    )
    restore.add_argument("backups_dir", type=Path, help="the live backups, read only")
    commands.add_parser(
        "reparse-model-files",
        help="read every request's 3MF again with the current parser and replace its details",
    )
    return parser


def _new_password(prompt: Prompt) -> str:
    password = prompt("Password: ")
    check_password_rules(password)
    if prompt("Repeat password: ") != password:
        raise AccountError("the passwords do not match")
    return password


def _backup(settings: Settings) -> int:
    source = database_file(settings.database_url)
    if source is not None:
        move_old_database(source)
    if settings.backup_dir is None or source is None or not source.exists():
        print("rc-admin: set BACKUP_DIR, and use a database file that exists", file=sys.stderr)
        return 1
    path = backup_database(source, settings.backup_dir, utcnow())
    removed = prune(settings.backup_dir)
    print(f"backup written: {path} ({len(removed)} old removed)")
    return 0


def _restore(settings: Settings, backups_dir: Path) -> int:
    try:
        report = restore_for_test(backups_dir, settings.database_url)
    except NoBackup as exc:
        print(f"rc-admin: {exc}", file=sys.stderr)
        return 1
    print(report)
    return 0


@contextmanager
def _session(settings: Settings) -> Iterator[Session]:
    """A session on the database, brought up to date first; its engine is disposed of
    afterwards."""
    prepare_schema(settings.database_url)
    engine = create_db_engine(settings.database_url)
    try:
        with create_session_factory(engine)() as session:
            yield session
    finally:
        engine.dispose()


def _reparse(settings: Settings) -> int:
    try:
        with _session(settings) as session:
            reparsed = reparse_model_files(session, ModelFiles(files_dir(settings.database_url)))
    except DatabaseNotReady as exc:
        print(f"rc-admin: {exc}", file=sys.stderr)
        return 1
    print(reparsed)
    return 0


def main(
    argv: Sequence[str] | None = None,
    *,
    prompt: Prompt = getpass.getpass,
    settings: Settings | None = None,
) -> int:
    args = _parser().parse_args(argv)
    settings = settings or Settings()
    if args.command == "backup":
        return _backup(settings)
    if args.command == "restore":
        return _restore(settings, args.backups_dir)
    if args.command == "reparse-model-files":
        return _reparse(settings)
    try:
        with _session(settings) as session:
            if args.command == "create-user":
                user = create_user(
                    session,
                    args.username,
                    _new_password(prompt),
                    Role(args.role),
                    requester=args.requester,
                )
                verb = "created"
            else:
                name = args.username.strip().lower()
                found = session.scalar(select(User).where(User.username == name))
                if found is None:
                    raise AccountError(f"no user named {name!r}")
                user = found
                set_password(session, user, _new_password(prompt))
                verb = "updated"
            session.commit()
            requester = ", requester" if user.requester else ""
            print(f"{verb} {user.username} ({user.role.value}{requester})")
    except (AccountError, DatabaseNotReady) as exc:
        print(f"rc-admin: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
