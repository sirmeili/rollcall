"""`rc-admin reparse-model-files`: every stored 3MF on a request read again (#311)."""

import secrets
from pathlib import Path
from typing import Any

import pytest

from rollcall.admin_cli import main
from rollcall.config import Settings
from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.request_models import FilamentChoice, PrintRequest
from rollcall.domain.enums import ModelFileKind, Priority, RequestStatus, Role
from rollcall.print_requests.files import files_dir
from rollcall.services.accounts import create_user

FIXTURES = Path(__file__).parent / "print_requests" / "fixtures" / "3mf"
PASSWORD = "correct horse battery"  # noqa: S105 - test value


@pytest.fixture
def settings(db_url: str) -> Settings:
    return Settings(database_url=db_url, _env_file=None)


def _fixture(name: str) -> bytes:
    return (FIXTURES / name).read_bytes()


def _saved(
    settings: Settings,
    content: bytes | None,
    *,
    kind: ModelFileKind = ModelFileKind.THREE_MF,
    details: dict[str, Any] | None = None,
    assignments: tuple[int | None, ...] = (),
    on_disk: bool = True,
) -> int:
    """A request saved with a model file (or none), its choices assigned to `assignments`."""
    stored = None
    if content is not None:
        stored = secrets.token_hex(16)
        if on_disk:
            directory = files_dir(settings.database_url)
            directory.mkdir(parents=True, exist_ok=True)
            (directory / stored).write_bytes(content)
    engine = create_db_engine(settings.database_url)
    with create_session_factory(engine)() as session:
        user = create_user(
            session, f"sam{secrets.token_hex(3)}", PASSWORD, Role.VIEWER, requester=True
        )
        request = PrintRequest(
            requester_id=user.id,
            title="A model",
            priority=Priority.NORMAL,
            status=RequestStatus.SUBMITTED,
            file_stored_name=stored,
            file_name=None if content is None else "model.3mf",
            file_kind=None if content is None else kind,
            model_details=details,
            choices=[
                FilamentChoice(
                    position=position,
                    catalog_uuid=f"uuid-{position}",
                    note="",
                    model_filament=assignment,
                )
                for position, assignment in enumerate(assignments)
            ],
        )
        session.add(request)
        session.commit()
        request_id = request.id
    engine.dispose()
    return request_id


def _request(settings: Settings, request_id: int) -> tuple[dict[str, Any] | None, list[int | None]]:
    """The request's model details, and its choices' assignments in order."""
    engine = create_db_engine(settings.database_url)
    with create_session_factory(engine)() as session:
        request = session.get_one(PrintRequest, request_id)
        found = (request.model_details, [c.model_filament for c in request.choices])
    engine.dispose()
    return found


def _reparse(settings: Settings) -> int:
    return main(["reparse-model-files"], settings=settings)


def test_a_request_saved_without_details_gets_them(settings: Settings) -> None:
    request = _saved(settings, _fixture("sliced-single-plate.gcode.3mf"))

    code = _reparse(settings)

    assert code == 0
    details, _ = _request(settings, request)
    assert details is not None
    assert [f["number"] for f in details["model_filaments"]] == [1, 2]
    assert details["sliced"] is True


def test_an_assignment_to_a_model_filament_that_is_gone_is_cleared(settings: Settings) -> None:
    # Read by an older parser that found three model filaments; the file has two.
    old = {"model_filaments": [{"number": n} for n in (1, 2, 3)], "warnings": []}
    request = _saved(
        settings,
        _fixture("sliced-single-plate.gcode.3mf"),
        details=old,
        assignments=(2, 3, None),
    )

    _reparse(settings)

    details, assignments = _request(settings, request)
    assert details is not None
    assert [f["number"] for f in details["model_filaments"]] == [1, 2]
    assert assignments == [2, None, None]


def test_it_prints_how_many_were_read_partly_read_and_unreadable(
    settings: Settings, capsys
) -> None:
    # Read whole: no warnings. Partly read: a project file isn't sliced, so it has warnings.
    _saved(settings, _fixture("sliced-single-plate.gcode.3mf"))
    _saved(settings, _fixture("orca-sliced.gcode.3mf"))
    _saved(settings, _fixture("project.3mf"))
    _saved(settings, b"not a zip any more")

    code = _reparse(settings)

    assert code == 0
    assert "read 2, partly read 1, unreadable 1" in capsys.readouterr().out


def test_a_file_missing_from_disk_keeps_its_details_and_assignments(
    settings: Settings, capsys
) -> None:
    old = {"model_filaments": [{"number": 1}], "warnings": []}
    request = _saved(
        settings, _fixture("project.3mf"), details=old, assignments=(1,), on_disk=False
    )

    _reparse(settings)

    assert _request(settings, request) == (old, [1])
    assert "unreadable 0, missing 1" in capsys.readouterr().out


def test_requests_with_no_3mf_are_left_alone(settings: Settings, capsys) -> None:
    stl = _saved(settings, b"solid cube\nendsolid cube\n", kind=ModelFileKind.STL)
    no_file = _saved(settings, None)

    _reparse(settings)

    assert _request(settings, stl) == (None, [])
    assert _request(settings, no_file) == (None, [])
    assert "read 0, partly read 0, unreadable 0" in capsys.readouterr().out
