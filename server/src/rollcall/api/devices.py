"""Register scanners, issue or revoke their tokens and delete revoked ones that have no
history (Admin role or the admin token), and receive their heartbeats. A scanner can also
revoke its own token when it is unlinked, a signed-in user at home can set up their own
phone, and a user's phone away from home reports its app version through the session."""

import logging
import secrets
from datetime import datetime, timedelta
from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Request, Response, status
from sqlalchemy import delete, func, select
from sqlalchemy.orm import InstrumentedAttribute, Session
from sqlalchemy.sql.expression import Exists

from rollcall.api.deps import get_session
from rollcall.api.schemas import (
    AccessToken,
    DeviceCreate,
    DeviceCreated,
    DeviceOut,
    Heartbeat,
    OwnDevice,
    Provisioning,
    Seen,
)
from rollcall.auth import (
    LOCAL_NETWORK_ONLY,
    REFUSED_HEADER,
    Admin,
    DbSession,
    ScannerDevice,
    SignedInUser,
    forbidden,
    hash_token,
    new_device_token,
    settings_of,
)
from rollcall.db.models import Device, Event
from rollcall.db.push_models import PushEndpoint
from rollcall.db.types import utcnow
from rollcall.net import is_trusted
from rollcall.services.scans import may_record

logger = logging.getLogger(__name__)
router = APIRouter(tags=["devices"])
SessionDep = Annotated[Session, Depends(get_session)]

NOT_YOUR_PHONE = "no such phone of yours"

# Scanners send a heartbeat every 5 minutes; three missed ones mark a scanner offline.
ONLINE_WINDOW = timedelta(minutes=15)
# Phones one user may have set up at once; unlinking or revoking one frees its place.
MAX_OWN_DEVICES = 5


def own_phone(session: DbSession, caller: SignedInUser, device_id: str) -> Device:
    """The signed-in user's phone `device_id`, if it isn't revoked; 404 otherwise, so a
    shared phone, another user's phone or a revoked one answers as a missing one does."""
    assert caller.user is not None  # noqa: S101 - guaranteed by SignedInUser
    device = session.get(Device, device_id)
    if device is None or device.user_id != caller.user.id or device.revoked_at is not None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, NOT_YOUR_PHONE)
    return device


def _stop_phone_notifications(session: Session, device: Device) -> None:
    """A revoked, unlinked or deleted phone's push endpoint goes, so it gets no more phone
    notifications, even if it is re-enabled, until it registers again."""
    session.execute(delete(PushEndpoint).where(PushEndpoint.device_id == device.id))


def _history_exists(device_id: str | InstrumentedAttribute[str]) -> Exists:
    """A device has history when at least one event names it. Given ``Device.id``, it
    is checked for each device a query selects."""
    return select(Event.id).where(Event.device_id == device_id).exists()


def _has_history(session: Session, device: Device) -> bool:
    return bool(session.scalar(select(_history_exists(device.id))))


def _deletable(device: Device, *, has_history: bool) -> bool:
    """Only a revoked device that has no history can be deleted."""
    return device.revoked_at is not None and not has_history


def is_online(device: Device, now: datetime) -> bool:
    return (
        device.revoked_at is None
        and device.last_seen_at is not None
        and now - device.last_seen_at <= ONLINE_WINDOW
    )


def _out(device: Device, *, has_history: bool) -> DeviceOut:
    return DeviceOut(
        id=device.id,
        name=device.name,
        created_at=device.created_at,
        last_seen_at=device.last_seen_at,
        fw_version=device.fw_version,
        queue_length=device.queue_length,
        online=is_online(device, utcnow()),
        revoked=device.revoked_at is not None,
        owner=device.user.username if device.user else None,
        deletable=_deletable(device, has_history=has_history),
    )


@router.post("/devices/heartbeat", status_code=status.HTTP_204_NO_CONTENT)
def heartbeat(body: Heartbeat, device: ScannerDevice, session: SessionDep) -> Response:
    """A scanner reports that it is online, its firmware version and its queue length."""
    device.last_seen_at = utcnow()
    device.fw_version = body.fw_version
    device.queue_length = body.queue_length
    session.commit()
    return Response(status_code=status.HTTP_204_NO_CONTENT)


@router.post("/devices/unlink", status_code=status.HTTP_204_NO_CONTENT)
def unlink(device: ScannerDevice, session: SessionDep) -> Response:
    """A scanner revokes its own token, as the phone app does when it is unlinked. The
    device stays listed, like one an admin revoked; rotating its token re-enables it."""
    device.revoked_at = utcnow()
    _stop_phone_notifications(session, device)
    session.commit()
    logger.info("device %s unlinked itself", device.id)
    return Response(status_code=status.HTTP_204_NO_CONTENT)


@router.get("/devices/provisioning", response_model=Provisioning)
def provisioning(device: ScannerDevice, request: Request, response: Response) -> Provisioning:
    """The tag key-derivation constant, for a scanner or the phone app after pairing, the
    Cloudflare Access service token for the phone app, when one is set, and whether the
    device may record actions (a Viewer's phone only looks spools up), whether it is a
    user's phone, which registers for phone notifications (a shared phone never does), and
    the currency every price shows in."""
    store = request.app.state.settings_store
    salt = store.secret("bambu_kdf_salt")
    if salt is None:
        raise HTTPException(
            status.HTTP_503_SERVICE_UNAVAILABLE, "The key-derivation salt is not set on the server"
        )
    response.headers["Cache-Control"] = "no-store"
    client_id = store.text("cf_access_client_id")
    client_secret = store.secret("cf_access_client_secret")
    access = (
        AccessToken(client_id=client_id, client_secret=client_secret.get_secret_value())
        if client_id and client_secret
        else None
    )
    return Provisioning(
        kdf_salt=salt.get_secret_value(),
        access=access,
        records=may_record(device),
        user_phone=device.user_id is not None,
        currency=store.currency(),
    )


@router.post("/devices/mine", response_model=DeviceCreated, status_code=status.HTTP_201_CREATED)
def set_up_own_device(
    body: OwnDevice, caller: SignedInUser, request: Request, session: SessionDep
) -> DeviceCreated:
    """The phone app sets itself up as the signed-in user's phone, after they sign in at
    home. Scanning works only on the home network, so this does too. The token is
    returned once and only its hash is stored."""
    assert caller.user is not None  # noqa: S101 - guaranteed by SignedInUser
    if not is_trusted(request, settings_of(request)):
        raise forbidden(
            "phones can be set up only on the home network",
            headers={REFUSED_HEADER: LOCAL_NETWORK_ONLY},
        )
    active = session.scalar(
        select(func.count())
        .select_from(Device)
        .where(Device.user_id == caller.user.id, Device.revoked_at.is_(None))
    )
    if (active or 0) >= MAX_OWN_DEVICES:
        raise HTTPException(
            status.HTTP_409_CONFLICT,
            f"you already have {MAX_OWN_DEVICES} phones set up; unlink one first",
        )
    token = new_device_token()
    device = Device(
        id=f"phone-{secrets.token_hex(4)}",
        name=body.name,
        token_hash=hash_token(token),
        user=caller.user,
    )
    session.add(device)
    session.commit()
    logger.info("user %s set up phone %s", caller.user.id, device.id)
    return DeviceCreated(**_out(device, has_history=False).model_dump(), token=token)


@router.post("/devices/mine/{device_id}/seen", status_code=status.HTTP_204_NO_CONTENT)
def own_phone_seen(
    device_id: str, body: Seen, caller: SignedInUser, session: DbSession
) -> Response:
    """A user's phone away from home reports its app version through the signed-in session,
    and learns from the 204 that it is a user's phone. Unlike device-token routes this
    answers from outside the home network (ADR 0006). The newest version reported wins,
    wherever from; the last-seen time stays, so the phone is not shown online."""
    device = own_phone(session, caller, device_id)
    device.fw_version = body.app_version
    session.commit()
    return Response(status_code=status.HTTP_204_NO_CONTENT)


@router.get("/devices", response_model=list[DeviceOut])
def list_devices(_: Admin, session: SessionDep) -> list[DeviceOut]:
    rows = session.execute(select(Device, _history_exists(Device.id)).order_by(Device.id))
    return [_out(device, has_history=has_history) for device, has_history in rows]


@router.post("/devices", response_model=DeviceCreated, status_code=status.HTTP_201_CREATED)
def register_device(body: DeviceCreate, _: Admin, session: SessionDep) -> DeviceCreated:
    """Register a scanner. The token is returned once and only its hash is stored."""
    if session.get(Device, body.id) is not None:
        raise HTTPException(status.HTTP_409_CONFLICT, "a device with this id already exists")
    token = new_device_token()
    device = Device(id=body.id, name=body.name, token_hash=hash_token(token))
    session.add(device)
    session.commit()
    return DeviceCreated(**_out(device, has_history=False).model_dump(), token=token)


@router.post("/devices/{device_id}/revoke", status_code=status.HTTP_204_NO_CONTENT)
def revoke_device(device_id: str, _: Admin, session: SessionDep) -> Response:
    """Revoke a scanner's token, and drop a phone's push endpoint. Revoking twice is
    harmless. The device stays listed; rotating its token re-enables it, and one with no
    history can then be deleted."""
    device = session.get(Device, device_id)
    if device is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such device")
    if device.revoked_at is None:
        device.revoked_at = utcnow()
        _stop_phone_notifications(session, device)
        session.commit()
    return Response(status_code=status.HTTP_204_NO_CONTENT)


@router.delete("/devices/{device_id}", status_code=status.HTTP_204_NO_CONTENT)
def delete_device(device_id: str, _: Admin, session: SessionDep) -> Response:
    """Delete a revoked device that has no history, with its push endpoint. It can't be
    re-enabled; it pairs again as a new device."""
    device = session.get(Device, device_id)
    if device is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such device")
    has_history = _has_history(session, device)
    if not _deletable(device, has_history=has_history):
        raise HTTPException(
            status.HTTP_409_CONFLICT,
            "this device is active; revoke it first, then delete it"
            if device.revoked_at is None
            else "this device has scan history, so it stays listed",
        )
    _stop_phone_notifications(session, device)
    session.delete(device)
    session.commit()
    logger.info("device %s deleted", device_id)
    return Response(status_code=status.HTTP_204_NO_CONTENT)


@router.post("/devices/{device_id}/rotate", response_model=DeviceCreated)
def rotate_token(device_id: str, _: Admin, session: SessionDep) -> DeviceCreated:
    """Issue a new token; the old one stops working at once. A revoked device is
    re-enabled with the new token. The token is returned once and only its hash is stored."""
    device = session.get(Device, device_id)
    if device is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such device")
    token = new_device_token()
    device.token_hash = hash_token(token)
    device.revoked_at = None
    session.commit()
    out = _out(device, has_history=_has_history(session, device))
    return DeviceCreated(**out.model_dump(), token=token)
