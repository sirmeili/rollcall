"""After 14 days of failed syncs the catalog read says it may be out of date."""

from datetime import timedelta

import catalog_rows
import pytest
from api_helpers import shown_catalog
from fastapi.testclient import TestClient
from sqlalchemy import update
from sqlalchemy.orm import Session
from stock_helpers import saved

from rollcall.db.catalog_models import CatalogSync, SyncResult
from rollcall.db.types import utcnow


def synced(client: TestClient) -> None:
    with saved(client) as session:
        catalog_rows.fill(session)


def failed(client: TestClient) -> None:
    with saved(client) as session:
        catalog_rows.record_sync(session, SyncResult.FAILED)


def out_of_date(client: TestClient) -> bool:
    return shown_catalog(client)["out_of_date"]


def age_successes(db: Session, days: float) -> None:
    """Move every successful sync `days` into the past."""
    db.execute(
        update(CatalogSync)
        .where(CatalogSync.result != SyncResult.FAILED)
        .values(finished_at=utcnow() - timedelta(days=days))
    )
    db.commit()


def test_a_new_catalog_is_not_out_of_date(client: TestClient) -> None:
    assert out_of_date(client) is False
    synced(client)
    assert out_of_date(client) is False


@pytest.mark.parametrize(("days", "expected"), [(13.9, False), (14, True), (30, True)])
def test_failures_for_14_days_since_the_last_success_make_it_out_of_date(
    client: TestClient, db: Session, days: float, expected: bool
) -> None:
    synced(client)
    failed(client)

    age_successes(db, days)

    assert out_of_date(client) is expected


def test_a_successful_sync_ends_it(client: TestClient, db: Session) -> None:
    synced(client)
    failed(client)
    age_successes(db, 20)
    assert out_of_date(client) is True

    with saved(client) as session:
        catalog_rows.record_sync(session, SyncResult.NOT_MODIFIED)

    assert out_of_date(client) is False


def test_an_old_success_is_not_out_of_date_until_a_sync_fails(
    client: TestClient, db: Session
) -> None:
    synced(client)
    age_successes(db, 20)

    assert out_of_date(client) is False
