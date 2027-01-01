"""The API's document, which the Rust front door serves, still describes the routes that are
here as they are (ADR-0034). It is one file for the routes in both processes."""

import json
from pathlib import Path

import pytest

DOCUMENT = Path(__file__).parents[2] / "server-rs" / "src" / "api_docs" / "openapi.json"


@pytest.fixture(scope="module")
def whole() -> dict:
    return json.loads(DOCUMENT.read_text(encoding="utf-8"))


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
