"""Who is told: the one place that decides who gets a kind of notification.

A person is told when their role lets them choose the kind, they chose it on that channel or
haven't chosen and its default is on, and their account isn't disabled.
"""

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.db.notification_models import NotificationChoice
from rollcall.domain.enums import Channel, NotificationKind
from rollcall.notifications.kinds import KINDS


def recipients(session: Session, kind: NotificationKind, channel: Channel) -> list[User]:
    """The users told about `kind` on `channel`, by id."""
    found = KINDS[kind]
    users = session.scalars(select(User).where(User.disabled_at.is_(None)).order_by(User.id))
    candidates = [user for user in users if user.role.allows(found.role)]
    chosen = dict(
        session.execute(
            select(NotificationChoice.user_id, NotificationChoice.on).where(
                NotificationChoice.kind == kind,
                NotificationChoice.channel == channel,
                NotificationChoice.user_id.in_([user.id for user in candidates]),
            )
        ).all()
    )
    return [user for user in candidates if chosen.get(user.id, found.defaults[channel])]
