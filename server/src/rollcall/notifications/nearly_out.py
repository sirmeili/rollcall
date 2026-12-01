"""Nearly out and Almost gone: when the database poll sees a spool in an AMS go from not
nearly out to nearly out, or from not almost gone to almost gone, a notification to each
person the resolver tells, about that spool."""

from collections.abc import Sequence

from sqlalchemy.orm import Session

from rollcall.domain.enums import NotificationKind
from rollcall.notifications.notification import Notification
from rollcall.notifications.notifier import Notifier
from rollcall.poll import Changes, NearlyOutSpool

NEARLY_OUT_SUBJECT = "Nearly out: {product} in {slot}"
NEARLY_OUT_SENTENCE = "{product} in {slot} has about {n}% left."
ALMOST_GONE_SUBJECT = "Almost gone: {product} in {slot}"
ALMOST_GONE_SENTENCE = "{product} in {slot} has about {n}% left and will soon run out."
OPEN_SPOOL = "Open the spool"


def nearly_out(spools: Sequence[NearlyOutSpool]) -> list[Notification]:
    """One notification per spool."""
    return _about(spools, NotificationKind.NEARLY_OUT, NEARLY_OUT_SUBJECT, NEARLY_OUT_SENTENCE)


def almost_gone(spools: Sequence[NearlyOutSpool]) -> list[Notification]:
    """One notification per spool."""
    return _about(spools, NotificationKind.ALMOST_GONE, ALMOST_GONE_SUBJECT, ALMOST_GONE_SENTENCE)


def _about(
    spools: Sequence[NearlyOutSpool], kind: NotificationKind, subject: str, sentence: str
) -> list[Notification]:
    return [
        Notification(
            kind,
            subject=subject.format(product=spool.product, slot=spool.slot),
            sentence=sentence.format(product=spool.product, slot=spool.slot, n=spool.remaining_pct),
            path=f"/spools/{spool.id}",
            link_text=OPEN_SPOOL,
        )
        for spool in spools
    ]


class NearlyOutNotifications:
    """The poll's listener that notifies about spools that became nearly out."""

    def __init__(self, notifier: Notifier) -> None:
        self._notifier = notifier

    def __call__(self, session: Session, changes: Changes) -> None:
        if changes.became_nearly_out:
            self._notifier.send(session, lambda: nearly_out(changes.became_nearly_out))


class AlmostGoneNotifications:
    """The poll's listener that notifies about spools that became almost gone."""

    def __init__(self, notifier: Notifier) -> None:
        self._notifier = notifier

    def __call__(self, session: Session, changes: Changes) -> None:
        if changes.became_almost_gone:
            self._notifier.send(session, lambda: almost_gone(changes.became_almost_gone))
