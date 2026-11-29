"""Reading every stored 3MF on a request again with the current parser (`rc-admin
reparse-model-files`, #311), so requests saved before 3MFs were read, and files read by an
older parser, get their details. Nothing is parsed when a page is viewed: this is the only
way stored details change after a file is saved.
"""

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.request_models import PrintRequest
from rollcall.domain.enums import ModelFileKind
from rollcall.print_requests.choices import model_filaments
from rollcall.print_requests.files import ModelFiles


def reparse_model_files(session: Session, files: ModelFiles) -> None:
    """Replace each request's 3MF details with the file read again. A choice matched to a
    model filament the file no longer has loses its match; the rest keep theirs."""
    requests = session.scalars(
        select(PrintRequest).where(
            PrintRequest.file_kind == ModelFileKind.THREE_MF,
            PrintRequest.file_stored_name.is_not(None),
        )
    )
    for request in requests:
        details = files.read_details(str(request.file_stored_name))
        request.model_details = None if details is None else details.as_json()
        kept = model_filaments(request.model_details)
        for choice in request.choices:
            if choice.model_filament not in kept:
                choice.model_filament = None
