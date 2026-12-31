"""Who is calling, and what they may do. Machine access stays on the LAN (see ADR-0006).

The Rust front door has the same rules for the routes it serves (`server-rs/src/callers/`), and
signing in, users' accounts and machine tokens are its own. A change here is made there too.

Three kinds of caller:

- A web app user, signed in with the `rc_session` cookie. Their role decides what they
  may do. Requests that change something must also send `X-Requested-With: rollcall`,
  which a page on another site cannot add.
- A scanner, with a device token: random, shown once at registration, stored only as a
  SHA-256 hash and refused once revoked. A phone that belongs to a user is also refused
  once that user is disabled, and records actions only if the user's role allows it.
- Home Assistant or a script, with a machine token made on the Settings page: it acts with
  the token's role, is stored only as a SHA-256 hash and is refused once revoked. Or with
  `ADMIN_TOKEN`, which acts as an Admin; if none is configured, it is refused.

Bearer tokens (device, machine and admin) are accepted only from `TRUSTED_NETWORKS`.
"""

import hashlib
import hmac
import secrets
from collections.abc import Callable
from dataclasses import dataclass
from datetime import timedelta
from typing import Annotated

from fastapi import Depends, HTTPException, Request, Response, status
from fastapi.security import HTTPAuthorizationCredentials, HTTPBearer
from fastapi.security.utils import get_authorization_scheme_param
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.api.deps import get_session
from rollcall.config import Settings
from rollcall.db.models import Device, MachineToken, User, UserSession
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role
from rollcall.net import is_trusted
from rollcall.services.accounts import find_session, renew_session

DEVICE_TOKEN_PREFIX = "rcd_"  # noqa: S105 - a public marker on device tokens, not a secret
MACHINE_TOKEN_PREFIX = "rcm_"  # noqa: S105 - a public marker on machine tokens
# Tokens issued before the rename keep working; #298 stops accepting them (see ADR-0026).
DEVICE_TOKEN_PREFIXES = (DEVICE_TOKEN_PREFIX, "ftd_")
MACHINE_TOKEN_PREFIXES = (MACHINE_TOKEN_PREFIX, "ftm_")
# A machine token's last use is saved at most this often, not on every request.
LAST_USED_STEP = timedelta(minutes=1)
SESSION_COOKIE = "rc_session"
CSRF_HEADER = "x-requested-with"
# The value the web app and the phones send in CSRF_HEADER.
CSRF_SENT_VALUE = "rollcall"
# The old value, still sent by phones not yet updated; #298 stops accepting it (ADR-0026).
CSRF_ACCEPTED_VALUES = frozenset({CSRF_SENT_VALUE, "filament-tracker"})
SAFE_METHODS = frozenset({"GET", "HEAD", "OPTIONS"})
# Where a renewed session's cookie waits for SessionRenewalMiddleware (request.state).
RENEWED_COOKIE = "renewed_session_cookie"

_bearer = HTTPBearer(auto_error=False)
Credentials = Annotated[HTTPAuthorizationCredentials | None, Depends(_bearer)]
DbSession = Annotated[Session, Depends(get_session)]


@dataclass(frozen=True)
class Principal:
    """The caller: a signed-in user, a scanner, a machine token, or the admin token (none
    of these)."""

    user: User | None = None
    session: UserSession | None = None
    device: Device | None = None
    token: MachineToken | None = None

    @property
    def user_id(self) -> int | None:
        """The signed-in user's ID; None for a scanner or a token, which act for no user."""
        return self.user.id if self.user is not None else None

    @property
    def token_id(self) -> int | None:
        """The machine token's ID; None for any other caller, the admin token included."""
        return self.token.id if self.token is not None else None

    @property
    def role(self) -> Role | None:
        """The caller's role; scanners have none."""
        if self.user is not None:
            return self.user.role
        if self.token is not None:
            return self.token.role
        return None if self.device is not None else Role.ADMIN


def new_device_token() -> str:
    return DEVICE_TOKEN_PREFIX + secrets.token_urlsafe(32)


def hash_token(token: str) -> str:
    return hashlib.sha256(token.encode()).hexdigest()


def unauthorized() -> HTTPException:
    return HTTPException(
        status.HTTP_401_UNAUTHORIZED,
        detail="Not signed in or invalid token",
        headers={"WWW-Authenticate": "Bearer"},
    )


# Marks the refusal of a bearer token from outside TRUSTED_NETWORKS, so the phone app can
# tell "away from home" (keep scans queued) from other refusals.
REFUSED_HEADER = "X-Rollcall-Refused"
LOCAL_NETWORK_ONLY = "local-network-only"


def forbidden(detail: str, headers: dict[str, str] | None = None) -> HTTPException:
    return HTTPException(status.HTTP_403_FORBIDDEN, detail=detail, headers=headers)


def problems(found: dict[str, str]) -> HTTPException:
    """A 422 naming what is wrong with each field, which the web app shows beside it."""
    return HTTPException(status.HTTP_422_UNPROCESSABLE_CONTENT, {"problems": found})


def settings_of(request: Request) -> Settings:
    return request.app.state.settings


def check_csrf(request: Request) -> None:
    """Refuse a state-changing cookie request that lacks the app's header."""
    if (
        request.method not in SAFE_METHODS
        and request.headers.get(CSRF_HEADER) not in CSRF_ACCEPTED_VALUES
    ):
        raise forbidden(f"missing {CSRF_HEADER} header")


def _is_admin_token(settings: Settings, token: str) -> bool:
    if settings.admin_token is None:
        return False
    expected = settings.admin_token.get_secret_value()
    return bool(expected) and hmac.compare_digest(token.encode(), expected.encode())


def _device_for(session: Session, token: str) -> Device | None:
    if not token.startswith(DEVICE_TOKEN_PREFIXES):
        return None
    device = session.scalar(select(Device).where(Device.token_hash == hash_token(token)))
    if device is None or device.revoked_at is not None:
        return None
    if device.user is not None and device.user.disabled_at is not None:
        return None
    return device


def _machine_token_for(session: Session, token: str) -> MachineToken | None:
    if not token.startswith(MACHINE_TOKEN_PREFIXES):
        return None
    found = session.scalar(select(MachineToken).where(MachineToken.token_hash == hash_token(token)))
    if found is None or found.revoked_at is not None:
        return None
    now = utcnow()
    if found.last_used_at is None or now - found.last_used_at >= LAST_USED_STEP:
        found.last_used_at = now
        session.commit()
    return found


def _from_bearer(request: Request, session: Session, token: str) -> Principal:
    settings = settings_of(request)
    if not is_trusted(request, settings):
        raise forbidden(
            "tokens are accepted only from the local network",
            headers={REFUSED_HEADER: LOCAL_NETWORK_ONLY},
        )
    if _is_admin_token(settings, token):
        return Principal()
    machine_token = _machine_token_for(session, token)
    if machine_token is not None:
        return Principal(token=machine_token)
    device = _device_for(session, token)
    if device is None:
        raise unauthorized()
    return Principal(device=device)


def set_session_cookie(request: Request, response: Response, token: str, days: int) -> None:
    response.set_cookie(
        SESSION_COOKIE,
        token,
        max_age=days * 24 * 3600,
        path="/",
        httponly=True,
        secure=settings_of(request).cookie_secure,
        samesite="strict",
    )


def _renew(request: Request, session: Session, user_session: UserSession) -> None:
    """Keep a session in use alive: renewed with a fresh cookie when less than half its
    time is left, so only a session unused for SESSION_DAYS ends by itself."""
    days = request.app.state.settings_store.session_days()
    if not renew_session(user_session, days, utcnow()):
        return
    session.commit()
    carrier = Response()
    set_session_cookie(request, carrier, request.cookies[SESSION_COOKIE], days)
    setattr(request.state, RENEWED_COOKIE, carrier.headers["set-cookie"])


def current_session(request: Request, session: Session) -> UserSession | None:
    """The live session for the request's cookie, if any."""
    token = request.cookies.get(SESSION_COOKIE)
    return find_session(session, token, utcnow()) if token else None


def get_principal(request: Request, credentials: Credentials, session: DbSession) -> Principal:
    if credentials is not None:
        return _from_bearer(request, session, credentials.credentials)
    user_session = current_session(request, session)
    if user_session is None:
        raise unauthorized()
    check_csrf(request)
    _renew(request, session, user_session)
    return Principal(user=user_session.user, session=user_session)


AnyPrincipal = Annotated[Principal, Depends(get_principal)]


def require_role(needed: Role, *, allow_device: bool = False) -> Callable[..., Principal]:
    """A dependency that admits callers whose role allows `needed`, and scanners if
    `allow_device` is set (the route then decides what a scanner may touch)."""

    def dependency(principal: AnyPrincipal) -> Principal:
        if principal.device is not None:
            if allow_device:
                return principal
            raise forbidden("scanners cannot use this endpoint")
        role = principal.role
        if role is None or not role.allows(needed):
            raise forbidden(f"requires the {needed.value} role")
        return principal

    return dependency


def require_user(principal: AnyPrincipal) -> Principal:
    """A signed-in web app user (not a token)."""
    if principal.user is None:
        raise forbidden("only signed-in users can use this endpoint")
    return principal


def require_device(request: Request, credentials: Credentials, session: DbSession) -> Device:
    if credentials is None:
        raise unauthorized()
    principal = _from_bearer(request, session, credentials.credentials)
    if principal.device is None:
        raise forbidden("only scanners can use this endpoint")
    return principal.device


def require_machine_token(request: Request, session: Session) -> Principal:
    """The caller at /mcp, which only a machine token may use (ADR-0027). No token, or an
    unknown or revoked one, gets 401; the admin token and a scanner's, 403."""
    scheme, token = get_authorization_scheme_param(request.headers.get("authorization"))
    if scheme.lower() != "bearer" or not token:
        raise unauthorized()
    principal = _from_bearer(request, session, token)
    if principal.token is None:
        raise forbidden("only machine tokens can use this endpoint")
    return principal


Viewer = Annotated[Principal, Depends(require_role(Role.VIEWER))]
Editor = Annotated[Principal, Depends(require_role(Role.EDITOR))]
Admin = Annotated[Principal, Depends(require_role(Role.ADMIN))]
EditorOrScanner = Annotated[Principal, Depends(require_role(Role.EDITOR, allow_device=True))]
SignedInUser = Annotated[Principal, Depends(require_user)]


def require_signed_in_editor(principal: Editor) -> Principal:
    """A signed-in Editor or Admin: for a change that records who made it, so a token,
    which acts for no user, is refused."""
    return require_user(principal)


SignedInEditor = Annotated[Principal, Depends(require_signed_in_editor)]
ScannerDevice = Annotated[Device, Depends(require_device)]
