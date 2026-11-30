"""Undo an event. Editors and the admin token may undo any event; a scanner only its own."""

from typing import Annotated
from uuid import UUID

from fastapi import APIRouter, Depends, HTTPException, status
from sqlalchemy.orm import Session

from rollcall.api.deps import get_session
from rollcall.api.scans import VIEW_ONLY
from rollcall.api.schemas import RevertResponse
from rollcall.auth import EditorOrScanner
from rollcall.db.models import Event
from rollcall.db.types import utcnow
from rollcall.domain.enums import EventSource
from rollcall.services.edits import hand_source
from rollcall.services.events import RevertError, revert_event
from rollcall.services.scans import may_record, spool_out

router = APIRouter(tags=["events"])


@router.post("/events/{event_id}/revert", response_model=RevertResponse)
def post_revert(
    event_id: UUID,
    caller: EditorOrScanner,
    session: Annotated[Session, Depends(get_session)],
) -> RevertResponse:
    target = session.get(Event, event_id)
    if target is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such event")
    device = caller.device
    if device is not None and target.device_id != device.id:
        raise HTTPException(status.HTTP_403_FORBIDDEN, "a scanner can only undo its own events")
    if device is not None and not may_record(device):
        raise HTTPException(status.HTTP_403_FORBIDDEN, VIEW_ONLY)
    try:
        revert = revert_event(
            session,
            target,
            EventSource.SCANNER if device else hand_source(caller.token_id),
            utcnow(),
            device_id=device.id if device else None,
            user_id=caller.user.id if caller.user else (device.user_id if device else None),
            machine_token_id=caller.token_id,
        )
    except RevertError as exc:
        raise HTTPException(status.HTTP_409_CONFLICT, str(exc)) from exc
    session.commit()
    return RevertResponse(
        revert_event_id=revert.id, reverted_event_id=target.id, spool=spool_out(target.spool)
    )
