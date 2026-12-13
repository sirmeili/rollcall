"""Request and response bodies of the API, including the scan a scanner sends."""

from datetime import datetime
from enum import StrEnum
from typing import Annotated
from uuid import UUID

from pydantic import AwareDatetime, BaseModel, ConfigDict, Field, StrictInt, StringConstraints

from rollcall.decoder.blocks import DATA_BLOCK_COUNT
from rollcall.domain.actions import ScreenAction
from rollcall.services.prices import MAX_PRICE_MINOR

HexBlock = Annotated[str, StringConstraints(pattern=r"^[0-9A-Fa-f]{32}$")]
DeviceId = Annotated[str, StringConstraints(pattern=r"^[a-z0-9][a-z0-9-]{0,63}$")]
PriceMinor = Annotated[
    StrictInt,
    Field(
        ge=0,
        le=MAX_PRICE_MINOR,
        description="Whole minor units of the currency (cents for USD), 0 to 10,000,000",
    ),
]


class Strict(BaseModel):
    model_config = ConfigDict(extra="forbid")


class ScanAction(StrEnum):
    RECEIVED = "received"
    OPENED = "opened"
    EMPTY = "empty"
    LOOKUP = "lookup"


class Feedback(StrEnum):
    """Scan response codes; the scanner maps each to a screen message and sound."""

    OK = "ok"
    OK_CREATED = "ok_created"
    ALREADY_IN_STATE = "already_in_state"
    FLAGGED = "flagged"
    UNREADABLE = "unreadable"
    ERROR = "error"


class ScanEvent(Strict):
    event_id: UUID
    device_id: DeviceId
    action: ScanAction
    tag_uid: Annotated[str, StringConstraints(pattern=r"^[0-9A-Fa-f]{8}$")]
    blocks: Annotated[list[HexBlock], Field(max_length=DATA_BLOCK_COUNT)]
    read_ok: bool
    scanned_at: AwareDatetime | None = None
    fw_version: Annotated[str, StringConstraints(max_length=32)] | None = None
    # The phone's Delivery price; it sets the spool price only when this scan receives the
    # spool. The handheld scanner never sends one.
    price_minor: PriceMinor | None = None


class ProductOut(BaseModel):
    id: int | None
    display_name: str
    filament_type: str
    color_rgba: str
    material_id: str | None
    variant_id: str | None
    # The phone fills its Delivery price field with it; None when unset or a new product.
    default_price_minor: int | None = None


class SpoolOut(BaseModel):
    id: int
    state: str
    received_at: datetime | None
    opened_at: datetime | None
    emptied_at: datetime | None
    remaining_pct: int | None


class OnOrderOut(BaseModel):
    """A spool whose arrival this scan took off its product's on order."""

    still_on_order: int


class ScanResponse(BaseModel):
    """The answer to a scan.

    For a lookup, `state`, `actions` and `suggested` drive the screen. `actions` has three
    slots (left, middle, right); a null slot is blank. For an action, they describe the
    spool after the action. `placeholder` is true when the spool shown is a manual
    placeholder that this tag will be linked to.
    """

    feedback: Feedback
    event_id: UUID | None = None
    state: str
    product: ProductOut | None = None
    spool: SpoolOut | None = None
    actions: list[ScreenAction | None]
    suggested: ScreenAction | None
    placeholder: bool = False
    on_order: OnOrderOut | None = None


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


class RevertResponse(BaseModel):
    revert_event_id: UUID
    reverted_event_id: UUID
    spool: SpoolOut
