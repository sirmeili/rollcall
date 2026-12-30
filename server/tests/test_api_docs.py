"""The API's document, which the Rust front door serves, still describes the routes that are
here as they are (ADR-0034). It is one file for the routes in both processes."""

import json
from pathlib import Path

import pytest

from rollcall.config import Settings
from rollcall.main import create_app

DOCUMENT = Path(__file__).parents[2] / "server-rs" / "src" / "api_docs" / "openapi.json"


@pytest.fixture(scope="module")
def whole() -> dict:
    return json.loads(DOCUMENT.read_text(encoding="utf-8"))


@pytest.fixture(scope="module")
def own() -> dict:
    return create_app(Settings(database_url="sqlite://", _env_file=None)).openapi()


def test_the_document_describes_every_route_as_it_is(whole: dict, own: dict) -> None:
    assert own["info"] == whole["info"]
    assert own["paths"]
    for path, operations in own["paths"].items():
        for method, operation in operations.items():
            assert whole["paths"].get(path, {}).get(method) == operation, f"{method} {path}"


def test_the_document_describes_every_schema_as_it_is(whole: dict, own: dict) -> None:
    for name, schema in own["components"]["schemas"].items():
        assert whole["components"]["schemas"].get(name) == schema, name


def _references(value: object) -> set[str]:
    if isinstance(value, dict):
        own = {value["$ref"]} if isinstance(value.get("$ref"), str) else set()
        return own.union(*map(_references, value.values()))
    if isinstance(value, list):
        return set().union(*map(_references, value))
    return set()


def test_every_schema_the_document_names_is_there_and_named(whole: dict) -> None:
    schemas = {f"#/components/schemas/{name}" for name in whole["components"]["schemas"]}

    assert _references(whole) == schemas
