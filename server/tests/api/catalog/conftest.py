"""A small catalog in the running app's database, for the catalog tests."""

import catalog_rows
import pytest
from fastapi.testclient import TestClient
from stock_helpers import saved


@pytest.fixture
def catalog(client: TestClient) -> None:
    """The catalog, as a sync stores it."""
    with saved(client) as session:
        catalog_rows.fill(session)
