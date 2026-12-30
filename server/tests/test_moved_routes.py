"""The API docs still describe the routes that the Rust front door serves (ADR-0034)."""

from rollcall.config import Settings
from rollcall.main import create_app


def _document() -> dict:
    return create_app(Settings(database_url="sqlite://", _env_file=None)).openapi()


def test_the_docs_describe_the_routes_that_moved_beside_those_that_did_not() -> None:
    paths = _document()["paths"]

    assert list(paths["/api/v1/health"]) == ["get"]
    assert set(paths["/api/v1/spools"]) == {"get", "post", "patch"}
    names = [parameter["name"] for parameter in paths["/api/v1/spools"]["get"]["parameters"]]
    assert names == ["state", "product_id", "type", "location", "q", "limit", "offset"]


def _references(value: object) -> set[str]:
    if isinstance(value, dict):
        own = {value["$ref"]} if isinstance(value.get("$ref"), str) else set()
        return own.union(*map(_references, value.values()))
    if isinstance(value, list):
        return set().union(*map(_references, value))
    return set()


def test_every_schema_the_docs_name_is_there() -> None:
    document = _document()

    schemas = {f"#/components/schemas/{name}" for name in document["components"]["schemas"]}
    assert "#/components/schemas/Page_SpoolRow_" in _references(document)
    assert _references(document) <= schemas
