from typing import Annotated

from fastapi import APIRouter, Depends, HTTPException, Request, status
from sqlalchemy.orm import Session

from rollcall.api.deps import get_session
from rollcall.api.schemas import ScanAction, ScanEvent, ScanResponse
from rollcall.app_settings.store import SettingsStore
from rollcall.auth import ScannerDevice
from rollcall.db.types import utcnow
from rollcall.services.scans import EventIdConflict, handle_scan, may_record

router = APIRouter(tags=["scans"])

# A Viewer's phone looks spools up but records nothing: its scans follow the user's role.
VIEW_ONLY = "this phone's account can look spools up but not record them"


@router.post("/scans", response_model=ScanResponse)
def post_scan(
    scan: ScanEvent,
    request: Request,
    device: ScannerDevice,
    session: Annotated[Session, Depends(get_session)],
) -> ScanResponse:
    """Submit a scan. A lookup reads only; an action records an event."""
    if scan.device_id != device.id:
        raise HTTPException(status.HTTP_403_FORBIDDEN, "device_id does not match the token")
    if scan.action != ScanAction.LOOKUP and not may_record(device):
        raise HTTPException(status.HTTP_403_FORBIDDEN, VIEW_ONLY)
    try:
        store: SettingsStore = request.app.state.settings_store
        return handle_scan(session, device, scan, utcnow(), store.similarity_cutoff())
    except EventIdConflict as exc:
        raise HTTPException(status.HTTP_409_CONFLICT, "event_id is already in use") from exc
