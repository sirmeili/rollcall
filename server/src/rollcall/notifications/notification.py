"""A notification, said once for every channel: what happened, the page it is about, and who
may be told. Each channel asks the resolver who is told on it, then sends its own way: an
email to each address (notifications/email.py), a push to each phone by Web Push or FCM
(phone.py)."""

from dataclasses import dataclass

from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.domain.enums import Channel, NotificationKind
from rollcall.notifications.recipients import recipients


@dataclass(frozen=True)
class Notification:
    kind: NotificationKind
    # The email's subject, and a phone notification's title: one line.
    subject: str
    # The one sentence saying what happened: the email's first line, and a phone
    # notification's text.
    sentence: str
    # The web app's page it is about ("/settings").
    path: str
    # What the email's link says.
    link_text: str

    def told(self, session: Session, channel: Channel) -> list[User]:
        """The users told about it on `channel`."""
        return recipients(session, self.kind, channel)
