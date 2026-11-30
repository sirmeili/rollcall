"""Who made a record, as the API names them: a person, a machine token (ADR-0027), or "a token"
for one with neither, which only a token could leave: the admin token, or a machine token
before tokens were recorded (#340, #341)."""

from dataclasses import dataclass
from typing import Self

from rollcall.auth import Principal
from rollcall.db.models import MachineToken, User

SOME_TOKEN = "a token"  # noqa: S105 - a label, not a secret


@dataclass(frozen=True)
class MadeBy:
    """Who makes a change: a signed-in user, a machine token (ADR-0028), or neither, for the
    admin token or RollCall itself."""

    user: User | None = None
    token: MachineToken | None = None

    @classmethod
    def of(cls, caller: Principal) -> Self:
        """The caller's user or machine token; neither for a scanner or the admin token."""
        return cls(caller.user, caller.token)

    @property
    def user_id(self) -> int | None:
        return self.user.id if self.user is not None else None

    @property
    def token_id(self) -> int | None:
        return self.token.id if self.token is not None else None


def made_by(user: User | None, token: MachineToken | None) -> str:
    """The person's username, else the machine token's name, even once revoked, else "a
    token"."""
    if user is not None:
        return user.username
    return token_name(token)


def token_name(token: MachineToken | None) -> str:
    """The machine token's name, even once revoked, else "a token"."""
    return token.name if token is not None else SOME_TOKEN
