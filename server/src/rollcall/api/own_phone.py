"""Finding the signed-in user's own phone, for the routes it reports in and registers for
phone notifications through."""

from fastapi import HTTPException, status

from rollcall.auth import DbSession, SignedInUser
from rollcall.db.models import Device

NOT_YOUR_PHONE = "no such phone of yours"


def own_phone(session: DbSession, caller: SignedInUser, device_id: str) -> Device:
    """The signed-in user's phone `device_id`, if it isn't revoked; 404 otherwise, so a
    shared phone, another user's phone or a revoked one answers as a missing one does."""
    assert caller.user is not None  # noqa: S101 - guaranteed by SignedInUser
    device = session.get(Device, device_id)
    if device is None or device.user_id != caller.user.id or device.revoked_at is not None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, NOT_YOUR_PHONE)
    return device
