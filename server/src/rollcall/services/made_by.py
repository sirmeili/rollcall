"""Who made a record, as the API names them: a person, a machine token (ADR-0027), or "a token"
for one with neither, which only a token could leave: the admin token, or a machine token
before tokens were recorded (#340, #341)."""

from rollcall.db.models import MachineToken, User

SOME_TOKEN = "a token"  # noqa: S105 - a label, not a secret


def made_by(user: User | None, token: MachineToken | None) -> str:
    """The person's username, else the machine token's name, even once revoked, else "a
    token"."""
    if user is not None:
        return user.username
    if token is not None:
        return token.name
    return SOME_TOKEN
