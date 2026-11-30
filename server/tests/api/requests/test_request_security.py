"""Security suite for print requests (see docs/testing.md): every route refuses no
credentials, scanners and machine tokens below its role; uploads stop at 95 MB without the
whole body being read, on their route only (20 MB for photos); a model file is never served
as something a browser would run, and a photo only as an image; holds are changed only by an
Editor or Admin, signed in or by machine token; a request's grams, holds and available
grams, and the requests holding a spool, are shown only to Editors and Admins; a hostile or
unreadable 3MF never refuses or errors its upload, no path from inside its zip reaches the
disk, and its details are shown only to those who see the request."""

import io
import zipfile
from collections.abc import Iterator
from dataclasses import replace
from pathlib import Path
from typing import Any

import pytest
from api_helpers import CSRF, PHOTO_UPLOADS, UPLOADS, admin, bearer, register
from api_helpers import REQUEST_ROUTES as ROUTES
from fastapi import FastAPI
from fastapi.testclient import TestClient
from PIL import Image
from request_helpers import REQUESTS, approve, move, person, request_body, stock, submitted

from rollcall.domain.enums import Role
from rollcall.print_requests.files import MAX_MODEL_BYTES, ModelFiles
from rollcall.print_requests.photos import MAX_PHOTO_BYTES


def _call(client: TestClient, method: str, path: str, headers: dict[str, str] | None = None) -> Any:
    if method in ("post", "put", "patch", "delete"):
        return client.request(method.upper(), path, json={}, headers=headers)
    return client.request(method.upper(), path, headers=headers)


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
def test_every_route_needs_credentials(
    client: TestClient, method: str, path: str, needed: Role | None
) -> None:
    assert _call(client, method, path).status_code == 401


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
def test_scanners_are_refused(
    client: TestClient, token: str, method: str, path: str, needed: Role | None
) -> None:
    assert _call(client, method, path, bearer(token)).status_code == 403


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
@pytest.mark.parametrize("role", list(Role))
def test_machine_tokens_act_only_with_their_role(
    client: TestClient, method: str, path: str, needed: Role | None, role: Role
) -> None:
    made = client.post("/api/v1/tokens", json={"name": "Script", "role": role}, headers=admin())

    status = _call(client, method, path, bearer(made.json()["token"])).status_code

    # A token is never a Requester; with a role that allows the route, it gets past the
    # check (to a 404 for a request that doesn't exist, or a 422 for an empty body).
    if needed is not None and role.allows(needed):
        assert status not in (401, 403)
    else:
        assert status == 403


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
def test_cookie_writes_need_the_csrf_header(
    app: FastAPI, client: TestClient, method: str, path: str, needed: Role | None
) -> None:
    sam = person(app, "sam", Role.ADMIN)
    if method == "get":
        pytest.skip("reads need no header")

    assert sam.request(method.upper(), path, json={}).status_code == 403


def test_another_users_request_reads_as_not_found_on_every_route(
    app: FastAPI, client: TestClient
) -> None:
    theirs = submitted(person(app, "maya"))["id"]
    sam = person(app, "sam")

    assert sam.get(f"{REQUESTS}/{theirs}").status_code == 404
    assert sam.get(f"{REQUESTS}/{theirs}/file").status_code == 404
    edit = sam.patch(f"{REQUESTS}/{theirs}", json=request_body(), headers=CSRF)
    assert edit.status_code == 404
    moved = sam.post(
        f"{REQUESTS}/{theirs}/moves",
        json={"from_status": "submitted", "to_status": "approved"},
        headers=CSRF,
    )
    assert moved.status_code == 404


# --- Holds --------------------------------------------------------------------------------

STAFF_ONLY = ("grams", "short_g", "holds", "available_g")


def test_a_requester_and_a_viewer_get_no_grams_shortfall_holds_or_available_grams(
    app: FastAPI, client: TestClient, token: str
) -> None:
    pla = stock(client, token, "000000FF", "PLA", "received")
    sam = person(app, "sam")
    vic = person(app, "vic")
    frank = person(app, "frank", Role.ADMIN, requester=False)
    choices = [{"product_id": pla, "note": ""}]
    sams, vics = submitted(sam, choices=choices), submitted(vic, choices=choices)
    for request in (sams, vics):
        assert approve(frank, request, grams=100).status_code == 200
    # Vic is a Viewer who no longer holds Requester, and still sees their own request.
    vic_id = next(
        u["id"]
        for u in client.get("/api/v1/users", headers=admin()).json()
        if u["username"] == "vic"
    )
    client.patch(f"/api/v1/users/{vic_id}", json={"requester": False}, headers=admin())

    for user, request in ((sam, sams), (vic, vics)):
        [shown] = user.get(f"{REQUESTS}/{request['id']}").json()["choices"]
        assert {field: shown[field] for field in STAFF_ONLY} == dict.fromkeys(STAFF_ONLY)
        assert shown["held"] is True
    [staff] = frank.get(f"{REQUESTS}/{sams['id']}").json()["choices"]
    assert all(staff[field] is not None for field in STAFF_ONLY)


@pytest.mark.parametrize("role", list(Role))
def test_the_requests_holding_a_spool_go_only_to_editors_and_admins(
    app: FastAPI, client: TestClient, token: str, role: Role
) -> None:
    pla = stock(client, token, "000000FF", "PLA", "received")
    sam = person(app, "sam")
    frank = person(app, "frank", Role.ADMIN, requester=False)
    mine = submitted(sam, choices=[{"product_id": pla, "note": ""}])
    assert approve(frank, mine, grams=100).status_code == 200
    spool = client.get(f"/api/v1/spools?product_id={pla}", headers=admin()).json()["items"][0]
    path = f"/api/v1/spools/{spool['id']}"
    made = client.post("/api/v1/tokens", json={"name": "Script", "role": role}, headers=admin())
    # A Requester of the role, holding the spool with their own request, and a token of it.
    callers = [
        (person(app, f"user-{role.value}", role, requester=True), {}),
        (client, bearer(made.json()["token"])),
    ]
    if role is Role.VIEWER:
        callers.append((sam, {}))

    for caller, headers in callers:
        shown = caller.get(path, headers=headers).json()
        assert shown["held_g"] == 100
        if role.allows(Role.EDITOR):
            assert shown["holding_requests"] == [{"id": mine["id"], "title": mine["title"]}]
        else:
            assert shown["holding_requests"] is None


# --- Uploads -------------------------------------------------------------------------------


class CountingBody:
    """A streamed body that counts how much of it was read."""

    def __init__(self, total: int, chunk: int = 1024 * 1024) -> None:
        self.total, self.chunk, self.sent = total, chunk, 0

    def __iter__(self) -> Iterator[bytes]:
        block = b"\0" * self.chunk
        while self.sent < self.total:
            size = min(self.chunk, self.total - self.sent)
            self.sent += size
            yield block[:size]


def _upload(user: TestClient, content: Any, **headers: str) -> Any:
    return user.post(
        UPLOADS,
        params={"name": "big.3mf"},
        content=content,
        headers={**CSRF, "Content-Type": "application/octet-stream", **headers},
    )


def test_an_upload_declared_over_95_mb_is_refused_before_it_is_read(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    body = CountingBody(MAX_MODEL_BYTES + 1)

    response = _upload(sam, body, **{"Content-Length": str(MAX_MODEL_BYTES + 1)})

    assert response.status_code == 413
    assert body.sent < body.total


def test_a_streamed_upload_over_95_mb_is_cut_off_and_not_kept(
    app: FastAPI, client: TestClient, files_dir: Path
) -> None:
    sam = person(app, "sam")
    body = CountingBody(MAX_MODEL_BYTES + 3 * 1024 * 1024)

    response = _upload(sam, iter(body))

    assert response.status_code == 413
    assert list(files_dir.iterdir()) == []


def test_the_larger_limit_is_for_the_upload_route_only(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    big = request_body(notes="x" * 20_000)

    response = sam.post(REQUESTS, json=big, headers=CSRF)

    assert response.status_code == 413


def test_a_file_is_never_served_as_a_page(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    html = b"solid <html><script>alert(1)</script></html>"
    upload = sam.post(
        UPLOADS,
        params={"name": "page.html"},
        content=html,
        headers={**CSRF, "Content-Type": "text/html"},
    ).json()
    created = submitted(sam, upload_id=upload["id"])

    response = sam.get(f"{REQUESTS}/{created['id']}/file")

    assert response.headers["content-type"] == "application/octet-stream"
    assert response.headers["content-disposition"].startswith("attachment;")
    assert response.headers["x-content-type-options"] == "nosniff"


# --- Model details -------------------------------------------------------------------------

LAUGHS = (
    '<?xml version="1.0"?><!DOCTYPE m [<!ENTITY a "haha"><!ENTITY b "&a;&a;&a;&a;&a;&a;">'
    '<!ENTITY c "&b;&b;&b;&b;&b;&b;">]><config>&c;</config>'
)


UNREADABLE = ["RollCall couldn't read this model's details."]
EXTERNAL = (
    '<?xml version="1.0"?><!DOCTYPE m [<!ENTITY x SYSTEM "file:///etc/passwd">]><model>&x;</model>'
)


def _zipped(entries: dict[str, str]) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, content in entries.items():
            archive.writestr(name, content)
    return buffer.getvalue()


def _hostile_3mf() -> bytes:
    return _zipped(
        {
            "3D/3dmodel.model": "<model/>",
            "Metadata/slice_info.config": LAUGHS,
            "Metadata/project_settings.config": "{not json",
            "../../escaped.config": "x",
            "/absolute.config": "x",
        }
    )


HOSTILE = {
    "laughs-in-the-model": _zipped({"3D/3dmodel.model": LAUGHS}),
    "external-entity": _zipped({"3D/3dmodel.model": EXTERNAL}),
    "too-many-entries": _zipped(
        {"3D/3dmodel.model": "<model/>", **{f"t/{n}.png": "" for n in range(2_001)}}
    ),
    "a-huge-config": _zipped(
        {
            "3D/3dmodel.model": "<model/>",
            "Metadata/model_settings.config": "<config>" + " " * (21 * 1024 * 1024),
        }
    ),
}


@pytest.mark.parametrize("content", HOSTILE.values(), ids=HOSTILE.keys())
def test_a_hostile_3mf_is_kept_with_what_couldnt_be_read(
    app: FastAPI, client: TestClient, content: bytes
) -> None:
    sam = person(app, "sam")
    response = _upload_3mf(sam, content)

    assert response.status_code == 201, response.text
    assert response.json()["details"]["warnings"]
    created = submitted(sam, upload_id=response.json()["id"])
    assert created["model_details"] == response.json()["details"]


def _upload_3mf(user: TestClient, content: bytes) -> Any:
    return user.post(
        UPLOADS,
        params={"name": "model.3mf"},
        content=content,
        headers={**CSRF, "Content-Type": "application/octet-stream"},
    )


def test_a_hostile_3mf_is_kept_and_no_zip_path_reaches_the_disk(
    app: FastAPI, client: TestClient, files_dir: Path
) -> None:
    response = _upload_3mf(person(app, "sam"), _hostile_3mf())

    assert response.status_code == 201, response.text
    assert response.json()["kind"] == "3mf"
    assert len(list(files_dir.iterdir())) == 1
    assert not list(files_dir.parent.rglob("escaped.config"))
    assert not list(files_dir.parent.rglob("absolute.config"))


def test_a_parser_that_fails_never_errors_the_upload(
    app: FastAPI, client: TestClient, files_dir: Path
) -> None:
    def failing(path: Path) -> None:
        raise RuntimeError("a bug in the parser")

    parts = app.state.print_requests
    app.state.print_requests = replace(
        parts, model_files=ModelFiles(files_dir, read_details=failing)
    )

    response = _upload_3mf(person(app, "sam"), _hostile_3mf())

    assert response.status_code == 201, response.text
    assert response.json()["details"]["warnings"] == UNREADABLE


def test_model_details_are_shown_only_to_those_who_see_the_request(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    upload = _upload_3mf(sam, _hostile_3mf()).json()
    created = submitted(sam, upload_id=upload["id"])
    path = f"{REQUESTS}/{created['id']}"

    assert sam.get(path).json()["model_details"] is not None
    hidden = person(app, "maya").get(path)
    assert hidden.status_code == 404
    assert "model_details" not in hidden.text


@pytest.fixture
def token(client: TestClient) -> str:
    return register(client)


# --- Photos --------------------------------------------------------------------------------


def _photo_upload(user: TestClient, content: Any, **headers: str) -> Any:
    return user.post(
        PHOTO_UPLOADS,
        params={"name": "big.jpg"},
        content=content,
        headers={**CSRF, "Content-Type": "application/octet-stream", **headers},
    )


def test_a_photo_upload_declared_over_20_mb_is_refused_before_it_is_read(
    app: FastAPI, client: TestClient
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    body = CountingBody(MAX_PHOTO_BYTES + 1)

    response = _photo_upload(frank, body, **{"Content-Length": str(MAX_PHOTO_BYTES + 1)})

    assert response.status_code == 413
    assert body.sent < body.total


def test_a_streamed_photo_upload_over_20_mb_is_cut_off_and_not_kept(
    app: FastAPI, client: TestClient, files_dir: Path
) -> None:
    frank = person(app, "frank", Role.ADMIN)

    response = _photo_upload(frank, iter(CountingBody(MAX_PHOTO_BYTES + 3 * 1024 * 1024)))

    assert response.status_code == 413
    assert not files_dir.exists() or list(files_dir.iterdir()) == []


def test_a_photo_is_served_as_an_image_and_never_sniffed(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    frank = person(app, "frank", Role.ADMIN)
    request_id = submitted(sam)["id"]
    # Approve lands on Waiting on Filament with nothing in stock.
    for at, to in [
        ("submitted", "approved"),
        ("waiting_on_filament", "queued"),
        ("queued", "printing"),
    ]:
        move(frank, request_id, at, to)
    buffer = io.BytesIO()
    Image.new("RGB", (8, 8)).save(buffer, "JPEG")
    photo = _photo_upload(frank, buffer.getvalue()).json()
    frank.post(
        f"{REQUESTS}/{request_id}/moves",
        json={"from_status": "printing", "to_status": "done", "photo_ids": [photo["id"]]},
        headers=CSRF,
    )

    response = sam.get(f"{REQUESTS}/{request_id}/photos/{photo['id']}")

    assert response.status_code == 200
    assert response.headers["content-type"] == "image/jpeg"
    assert response.headers["x-content-type-options"] == "nosniff"
    assert response.headers["content-disposition"].startswith("inline;")
    # Another user's request reads as not found, photos included.
    maya = person(app, "maya")
    assert maya.get(f"{REQUESTS}/{request_id}/photos/{photo['id']}").status_code == 404
