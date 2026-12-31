"""Request and response bodies of the device routes, and what other bodies share."""

from datetime import datetime
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field, StringConstraints

DeviceId = Annotated[str, StringConstraints(pattern=r"^[a-z0-9][a-z0-9-]{0,63}$")]


class Strict(BaseModel):
    model_config = ConfigDict(extra="forbid")


class DeviceCreate(Strict):
    id: DeviceId
    name: Annotated[str, StringConstraints(min_length=1, max_length=100)]


class DeviceOut(BaseModel):
    id: str
    name: str
    created_at: datetime
    last_seen_at: datetime | None
    fw_version: str | None
    queue_length: int | None = Field(description="Scans in the offline queue at the last heartbeat")
    online: bool = Field(description="Not revoked, and seen in the last 15 minutes")
    revoked: bool
    owner: str | None = Field(
        default=None, description="The user a phone belongs to; none for a shared scanner"
    )
    deletable: bool = Field(
        default=False, description="Revoked and no event names it, so it can be deleted"
    )


class OwnDevice(Strict):
    """A signed-in user's phone setting itself up; the name says which phone it is."""

    name: Annotated[
        str,
        StringConstraints(
            min_length=1, max_length=60, strip_whitespace=True, pattern=r"^[^\x00-\x1f\x7f]+$"
        ),
    ]


# A scanner's firmware version, or the phone app's version.
VersionString = Annotated[str, StringConstraints(min_length=1, max_length=32)]


class Heartbeat(Strict):
    """Sent by a scanner every 5 minutes."""

    fw_version: VersionString
    queue_length: Annotated[int, Field(ge=0, le=100_000)]


class AppVersionReport(Strict):
    """Sent by a user's phone away from home, through the signed-in session."""

    app_version: VersionString


class AccessToken(BaseModel):
    client_id: str
    client_secret: str


class Provisioning(BaseModel):
    kdf_salt: str = Field(description="The tag key-derivation constant, as upper-case hex")
    access: AccessToken | None = Field(
        default=None,
        description="The Cloudflare Access service token the phone app sends to pass Access "
        "away from home, when both parts are set",
    )
    records: bool = Field(
        default=True,
        description="Whether the device may record actions; false for a Viewer's phone",
    )
    user_phone: bool = Field(
        default=False,
        description="Whether the device is a user's phone (set up by signing in), which "
        "registers for phone notifications; false for a shared phone",
    )
    currency: str = Field(
        default="USD",
        description="The currency every price shows in, such as USD (ISO 4217): a phone "
        "paired with a code has no signed-in user to read it from",
    )


class DeviceCreated(DeviceOut):
    token: str = Field(description="Shown once; only a hash is stored.")
