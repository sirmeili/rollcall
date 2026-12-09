"""ADR-0014: Print Requests depends on Inventory, never the reverse. Reads each Inventory
module's imports and fails on any import of Print Requests.

ADR-0023: the request routes, the admin command line and the MCP server reach Print Requests
only through its interface."""

import ast
from collections.abc import Iterable
from pathlib import Path

import rollcall

PACKAGE = Path(rollcall.__file__).parent
PRINT_REQUESTS = ("rollcall.print_requests", "rollcall.db.request_models")

# The request and collection routes, which call Print Requests.
REQUEST_ROUTES = (
    "api/collection_schemas.py",
    "api/collections.py",
    "api/request_collections.py",
    "api/requests.py",
    "api/request_files.py",
    "api/request_holds.py",
    "api/request_job_usage.py",
    "api/request_photos.py",
    "api/request_print_jobs.py",
    "api/request_schemas.py",
    "api/request_views.py",
)

# Everything outside Print Requests that calls it: the request routes; the admin command
# line, whose reparse-model-files reads requests' files again; and the MCP server, which
# turns a refusal from the request routes it calls into a tool error, and whose request
# tools bind Print Requests as those routes do (ADR-0027).
INTERFACE_CALLERS = (
    *REQUEST_ROUTES,
    "admin_cli.py",
    "mcp_server/server.py",
    "mcp_server/requests.py",
)

# The one Print Requests module its callers may import: the interface, with its
# dataclasses, Gate and Refused.
INTERFACE = ("rollcall.print_requests.interface",)

# Print Requests' own code, its callers, and the app wiring, which sees both modules.
NOT_INVENTORY = (
    "print_requests/*",
    # Its packages, such as the 3MF parser (print_requests/model_details).
    "print_requests/*/*",
    "db/request_models.py",
    *INTERFACE_CALLERS,
    "main.py",
)

# Imports that were there before this test. models.py puts every table on Base, and auth
# answers /auth/me's has_requests. Each is allowed in that file only.
KNOWN = {
    "db/models.py": {"rollcall.db.request_models"},
    "api/auth.py": {"rollcall.print_requests.access"},
}


def _inventory_files() -> list[Path]:
    return [
        path
        for path in PACKAGE.rglob("*.py")
        if not any(path.relative_to(PACKAGE).match(pattern) for pattern in NOT_INVENTORY)
    ]


def _imports(path: Path) -> set[str]:
    found: set[str] = set()
    for node in ast.walk(ast.parse(path.read_text(encoding="utf-8"))):
        if isinstance(node, ast.Import):
            found.update(alias.name for alias in node.names)
        elif isinstance(node, ast.ImportFrom) and node.module:
            found.add(node.module)
            found.update(f"{node.module}.{alias.name}" for alias in node.names)
    return found


def _within(name: str, modules: Iterable[str]) -> bool:
    return any(name == m or name.startswith(f"{m}.") for m in modules)


def _print_requests(names: set[str]) -> set[str]:
    return {name for name in names if _within(name, PRINT_REQUESTS)}


def test_inventory_never_imports_print_requests() -> None:
    found = {}
    for path in _inventory_files():
        name = path.relative_to(PACKAGE).as_posix()
        known = KNOWN.get(name, set())
        imported = {i for i in _print_requests(_imports(path)) if not _within(i, known)}
        if imported:
            found[name] = sorted(imported)

    assert found == {}


def test_callers_import_only_the_print_requests_interface() -> None:
    found = {}
    for name in INTERFACE_CALLERS:
        imported = {
            i for i in _print_requests(_imports(PACKAGE / name)) if not _within(i, INTERFACE)
        }
        if imported:
            found[name] = sorted(imported)

    assert found == {}


def test_the_hold_service_and_its_table_are_checked() -> None:
    names = {path.relative_to(PACKAGE).as_posix() for path in _inventory_files()}

    assert {"services/holds.py", "db/models.py"} <= names


def test_the_shopping_list_is_checked() -> None:
    names = {path.relative_to(PACKAGE).as_posix() for path in _inventory_files()}

    assert {"services/shopping_list/read.py", "api/shopping_list.py"} <= names


def test_an_import_of_print_requests_is_found(tmp_path: Path) -> None:
    module = tmp_path / "leaky.py"
    module.write_text(
        "from rollcall.print_requests import pipeline\nimport rollcall.db.request_models\n",
        encoding="utf-8",
    )

    assert _print_requests(_imports(module)) == {
        "rollcall.print_requests",
        "rollcall.print_requests.pipeline",
        "rollcall.db.request_models",
    }
