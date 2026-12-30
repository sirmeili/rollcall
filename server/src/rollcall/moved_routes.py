"""The API docs of the routes that have moved to the Rust front door (`server-rs/`, ADR-0034).

A client sees one API, so `/docs` and `/openapi.json` still describe all of it. This server no
longer has the routes that moved, so their part of the document is kept in `moved_routes.json`,
as it was when they moved. A change to one of them in Rust is made there too.
"""

import json
from functools import cache
from pathlib import Path
from typing import Any

from fastapi import FastAPI


@cache
def moved_routes() -> dict[str, Any]:
    """The moved routes' `paths`, and the `schemas` that only they use."""
    text = Path(__file__).with_suffix(".json").read_text(encoding="utf-8")
    return json.loads(text)


def describe_moved_routes(app: FastAPI) -> None:
    """Add the moved routes to the app's OpenAPI document."""
    own_document = app.openapi

    def document() -> dict[str, Any]:
        if app.openapi_schema is None:
            whole = own_document()
            for path, operations in moved_routes()["paths"].items():
                whole["paths"][path] = operations | whole["paths"].get(path, {})
            whole["components"]["schemas"] |= moved_routes()["schemas"]
        return own_document()

    app.openapi = document  # type: ignore[method-assign]
