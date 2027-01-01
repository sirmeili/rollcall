"""The kinds of notification this server sends: who may be told each, and what each channel
defaults to. The Rust front door sends the others, and has the whole list
(`server-rs/src/notifications/recipients.rs`)."""

from collections.abc import Mapping
from dataclasses import dataclass

from rollcall.domain.enums import Channel, NotificationKind, Role


@dataclass(frozen=True)
class Kind:
    # The role that lets a user choose it, and so be told it.
    role: Role
    # What each channel is for a user who hasn't chosen.
    defaults: Mapping[Channel, bool]


KINDS = {
    NotificationKind.BACKUP_FAILED: Kind(Role.ADMIN, {Channel.EMAIL: False, Channel.PHONE: True}),
}
