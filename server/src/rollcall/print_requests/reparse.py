"""Reading every stored 3MF on a request again with the current parser (`rc-admin
reparse-model-files`, #311), so requests saved before 3MFs were read, and files read by an
older parser, get their details. Nothing is parsed when a page is viewed: this is the only
way stored details change after a file is saved.

Each file read again counts as one of:

- read: its details have no warnings
- partly read: it has warnings, but its model was read (a file that isn't sliced, say)
- unreadable: its model couldn't be read, so its details are just that one warning

A file missing from the request-files directory is counted as missing and left as it was.

The command line reaches this through the interface, and it commits here (ADR-0023).
"""

from dataclasses import dataclass

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.request_models import PrintRequest
from rollcall.domain.enums import ModelFileKind
from rollcall.print_requests.files import ModelFiles
from rollcall.print_requests.model_details.shape import UNREADABLE, ModelDetails


@dataclass
class Reparsed:
    """How many files were read, partly read, unreadable and missing."""

    read: int = 0
    partly_read: int = 0
    unreadable: int = 0
    missing: int = 0

    def count(self, details: ModelDetails) -> None:
        warnings = details.warnings
        if UNREADABLE in warnings:
            self.unreadable += 1
        elif warnings:
            self.partly_read += 1
        else:
            self.read += 1

    def __str__(self) -> str:
        return (
            f"model files read {self.read}, partly read {self.partly_read},"
            f" unreadable {self.unreadable}, missing {self.missing}"
        )


def reparse_model_files(session: Session, files: ModelFiles) -> Reparsed:
    """Replace each request's 3MF details with the file read again, and commit. A choice
    assigned to a model filament the file no longer has loses its assignment; the rest keep
    theirs."""
    reparsed = Reparsed()
    requests = session.scalars(
        select(PrintRequest).where(
            PrintRequest.file_kind == ModelFileKind.THREE_MF,
            PrintRequest.file_stored_name.is_not(None),
        )
    )
    for request in requests:
        if not files.exists(request.file_stored_name):
            reparsed.missing += 1
            continue
        details = files.read_details(str(request.file_stored_name))
        request.model_details = details.as_json()
        reparsed.count(details)
        kept = {found.number for found in details.model_filaments}
        for choice in request.choices:
            if choice.model_filament not in kept:
                choice.model_filament = None
    session.commit()
    return reparsed
