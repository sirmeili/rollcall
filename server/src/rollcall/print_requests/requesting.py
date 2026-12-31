"""Uploading a request's model file, and downloading it (ADR-0023). The Rust front door
(`server-rs/src/print_requests/`) saves the request that an upload is for."""

from collections.abc import AsyncIterator
from dataclasses import dataclass
from pathlib import Path
from uuid import UUID

from rollcall.auth import Principal
from rollcall.domain.enums import ModelFileKind
from rollcall.print_requests.core import Core
from rollcall.print_requests.gates import Gate
from rollcall.print_requests.model_details import ModelDetails
from rollcall.print_requests.refused import Refused
from rollcall.print_requests.suggestions import SuggestedDetails, suggested_details

NO_FILE = "this request has no file"


@dataclass(frozen=True)
class StoredModel:
    """A request's model file on disk, and the name to download it as."""

    path: Path
    name: str


@dataclass(frozen=True)
class ModelUpload:
    """A model file kept until a request is saved with it, by sending its id."""

    id: UUID
    name: str
    size: int
    kind: ModelFileKind
    # A 3MF's details, with each model filament's suggested in-stock products; None for an
    # STL. A 3MF whose model can't be read has just a warning.
    details: SuggestedDetails | None


class Requesting(Core):
    async def upload_model(
        self, caller: Principal, name: str, body: AsyncIterator[bytes]
    ) -> ModelUpload:
        """Keep a Requester's 3MF or STL, read from `body` as it arrives, and commit; INVALID
        when it is neither. Whatever `body` raises (the client going away) is raised as is,
        with nothing kept."""
        user = self.check(caller, Gate.SUBMIT)
        kept = await self._parts.model_files.receive(
            self._session, user, name, body, self._parts.clock.now()
        )
        self._session.commit()
        return ModelUpload(
            id=kept.id,
            name=kept.file_name,
            size=kept.size,
            kind=kept.kind,
            details=suggested_details(
                self._session,
                ModelDetails.from_json(kept.model_details),
                self._parts.settings.similarity_cutoff(),
            ),
        )

    def model_file(self, caller: Principal, request_id: int) -> StoredModel:
        """The request's model file, to download; NOT_FOUND when it has none on disk."""
        self.check(caller, Gate.OPEN)
        found = self._find(caller, request_id)
        stored = found.file_stored_name
        if stored is None or not self._parts.model_files.exists(stored):
            raise Refused.not_found(NO_FILE)
        return StoredModel(self._parts.model_files.path(stored), found.file_name or "model")
