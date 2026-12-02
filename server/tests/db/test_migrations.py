from pathlib import Path

import pytest
from alembic.autogenerate import compare_metadata
from alembic.migration import MigrationContext
from alembic.util import CommandError
from sqlalchemy import Engine, inspect, text
from sqlalchemy.exc import IntegrityError

from rollcall.db.engine import create_db_engine
from rollcall.db.migrate import downgrade, upgrade
from rollcall.db.models import Base

TABLES = {"product", "spool", "spool_hold", "tag", "event", "device", "printer", "user", "session"}


def test_upgrade_creates_every_table(engine: Engine) -> None:
    assert TABLES <= set(inspect(engine).get_table_names())


def test_migrations_match_the_models(engine: Engine) -> None:
    with engine.connect() as connection:
        diff = compare_metadata(MigrationContext.configure(connection), Base.metadata)

    assert diff == []


def test_upgrade_is_safe_to_run_twice(engine: Engine, db_url: str) -> None:
    upgrade(db_url)

    assert TABLES <= set(inspect(engine).get_table_names())


def test_upgrade_leaves_a_current_database_as_it_is(engine: Engine, db_url: str) -> None:
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO user (id, username, password_hash, role, password_changed_at,"
                " created_at) VALUES (1, 'frank', 'x', 'admin', :w, :w)"
            ),
            {"w": "2026-11-21 12:00:00.000000"},
        )

    def revision_schema_and_rows() -> tuple[object, ...]:
        with engine.connect() as connection:
            revision = MigrationContext.configure(connection).get_current_revision()
            schema = connection.execute(
                text("SELECT type, name, sql FROM sqlite_master ORDER BY name")
            ).all()
            users = connection.execute(text("SELECT id, username FROM user")).all()
        return revision, schema, users

    before = revision_schema_and_rows()
    revision, _, _ = before
    assert revision is not None

    upgrade(db_url)

    assert revision_schema_and_rows() == before


def test_upgrade_refuses_a_database_at_an_unknown_revision(engine: Engine, db_url: str) -> None:
    with engine.begin() as connection:
        connection.execute(text("UPDATE alembic_version SET version_num = 'notarevision'"))

    with pytest.raises(CommandError):
        upgrade(db_url)


def test_downgrade_removes_every_table(db_url: str) -> None:
    upgrade(db_url)
    downgrade(db_url, "base")

    engine = create_db_engine(db_url)
    assert not TABLES & set(inspect(engine).get_table_names())
    engine.dispose()


def test_upgrade_from_an_empty_database(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'empty.db'}"

    upgrade(url)

    engine = create_db_engine(url)
    assert TABLES <= set(inspect(engine).get_table_names())
    engine.dispose()


def _catalog_variant_columns(url: str) -> list[str]:
    engine = create_db_engine(url)
    columns = [c["name"] for c in inspect(engine).get_columns("catalog_variant")]
    engine.dispose()
    return columns


def test_the_gradient_column_comes_and_goes_with_a_synced_catalog(tmp_path: Path) -> None:
    # A synced catalog has sizes referencing its colors, and foreign keys are on: a migration
    # that copies and drops catalog_variant fails on it.
    url = f"sqlite:///{tmp_path / 'synced.db'}"
    upgrade(url, "06a52b9751a5")
    engine = create_db_engine(url)
    with engine.begin() as connection:
        connection.execute(
            text("INSERT INTO catalog_brand VALUES ('b', 'Bambu Lab', '[]')"),
        )
        connection.execute(
            text(
                "INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material,"
                " moved_from) VALUES ('f', 'b', 0, 'PLA Basic Gradient', 'PLA', '[]')"
            )
        )
        connection.execute(
            text(
                "INSERT INTO catalog_variant (uuid, filament_uuid, position, name, color_hex,"
                " extra_hexes, discontinued, moved_from)"
                " VALUES ('v', 'f', 0, 'Dusk Glare', 'ED9558', '[\"CE4406\"]', 0, '[]')"
            )
        )
        connection.execute(
            text(
                "INSERT INTO catalog_size (uuid, variant_uuid, filament_weight, refill,"
                " discontinued, purchase_links, moved_from) VALUES ('s', 'v', 1000, 0, 0, '[]',"
                " '[]')"
            )
        )
        connection.execute(
            text(
                "INSERT INTO catalog_sync (started_at, finished_at, result, dataset_version, etag,"
                " last_modified) VALUES ('2026-11-16 04:00:00.000000',"
                " '2026-11-16 04:00:05.000000', 'updated', '2026.11.15', '\"abc\"',"
                " 'Sun, 15 Nov 2026 02:22:51 GMT')"
            )
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        rows = connection.execute(text("SELECT uuid, gradient FROM catalog_variant")).all()
        sizes = connection.execute(text("SELECT count(*) FROM catalog_size")).scalar()
        sync = connection.execute(
            text("SELECT dataset_version, etag, last_modified FROM catalog_sync")
        ).all()
    engine.dispose()
    # Not known until the next sync fills it in.
    assert [tuple(row) for row in rows] == [("v", 0)]
    assert sizes == 1
    # So that sync downloads the export in full, even when OFDB has nothing new.
    assert [tuple(row) for row in sync] == [("2026.11.15", None, None)]

    downgrade(url, "06a52b9751a5")

    assert "gradient" not in _catalog_variant_columns(url)


def test_products_already_made_from_the_ams_are_marked(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'old.db'}"
    upgrade(url, "92998d06ecab")
    engine = create_db_engine(url)
    when = "2026-11-10 12:00:00.000000"
    product = (
        "INSERT INTO product (id, filament_type, color_rgba, display_name,"
        " low_stock_threshold, provisional, created_at) VALUES (:id, 'PETG', '000000FF', :name,"
        " 0, :provisional, :when)"
    )
    spool = (
        "INSERT INTO spool (id, product_id, tray_uid, created_at) VALUES (:id, :p, :tray, :when)"
    )
    event = (
        "INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)"
        " VALUES (:id, :spool, 'opened', :source, :when, :when, 0)"
    )
    with engine.begin() as connection:
        # 1: made by the AMS; 2: by hand, a placeholder opened in the web app;
        # 3: from a tag, later seen by the AMS.
        for id_, name, provisional in [(1, "PETG HF Black", 1), (2, "Hand", 1), (3, "Tag", 0)]:
            connection.execute(
                text(product), {"id": id_, "name": name, "provisional": provisional, "when": when}
            )
        for id_, tray in [(1, "A" * 32), (2, None), (3, "B" * 32)]:
            connection.execute(text(spool), {"id": id_, "p": id_, "tray": tray, "when": when})
        for id_, spool_id, source in [(1, 1, "ams"), (2, 2, "ui"), (3, 3, "ams")]:
            connection.execute(
                text(event),
                {"id": f"{id_:032x}", "spool": spool_id, "source": source, "when": when},
            )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        marked = connection.execute(text("SELECT id, from_ams FROM product ORDER BY id")).all()
    engine.dispose()
    assert [tuple(row) for row in marked] == [(1, 1), (2, 0), (3, 0)]


def test_catalog_links_upgrade_a_synced_catalog_with_products(tmp_path: Path) -> None:
    # Products have spools pointing at them and the catalog has synced: a migration that
    # copies and drops product fails on it.
    url = f"sqlite:///{tmp_path / 'synced.db'}"
    upgrade(url, "d02002b943bd")
    engine = create_db_engine(url)
    when = "2026-11-16 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO product (id, material_id, variant_id, filament_type, color_rgba,"
                " display_name, low_stock_threshold, nearly_out_pct, provisional, from_ams,"
                " created_at) VALUES (1, 'GFA00', 'A00-K0', 'PLA', '000000FF', 'PLA Basic Black',"
                " 0, 15, 0, 0, :when)"
            ),
            {"when": when},
        )
        connection.execute(
            text("INSERT INTO spool (id, product_id, tray_uid, created_at) VALUES (1, 1, :t, :w)"),
            {"t": "A" * 32, "w": when},
        )
        connection.execute(
            text(
                "INSERT INTO catalog_sync (started_at, finished_at, result, dataset_version)"
                " VALUES (:w, :w, 'updated', '2026.11.15')"
            ),
            {"w": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        sync = connection.execute(text("SELECT source, dataset_version FROM catalog_sync")).all()
        product = connection.execute(
            text(
                "SELECT display_name, catalog_auto_uuid, catalog_manual_uuid, catalog_manual_by"
                " FROM product"
            )
        ).all()
        spools = connection.execute(text("SELECT count(*) FROM spool")).scalar()
    engine.dispose()
    # The syncs so far were OFDB's; products are linked by the next sync.
    assert [tuple(row) for row in sync] == [("ofdb", "2026.11.15")]
    assert [tuple(row) for row in product] == [("PLA Basic Black", None, None, None)]
    assert spools == 1

    downgrade(url, "d02002b943bd")

    engine = create_db_engine(url)
    columns = [c["name"] for c in inspect(engine).get_columns("product")]
    tables = inspect(engine).get_table_names()
    engine.dispose()
    assert not [c for c in columns if c.startswith("catalog_")]
    assert "bambu_color_code" not in tables


def test_requester_upgrades_existing_users_left_off(tmp_path: Path) -> None:
    # Sessions point at the users: a migration that copies and drops user fails on it.
    url = f"sqlite:///{tmp_path / 'users.db'}"
    upgrade(url, "5b8e1c7d2a94")
    engine = create_db_engine(url)
    when = "2026-11-17 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO user (id, username, password_hash, role, password_changed_at,"
                " created_at) VALUES (1, 'frank', 'x', 'admin', :w, :w),"
                " (2, 'sam', 'x', 'viewer', :w, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO session (token_hash, user_id, created_at, expires_at, last_seen_at)"
                " VALUES (:t, 2, :w, :w, :w)"
            ),
            {"t": "a" * 64, "w": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        users = connection.execute(text("SELECT username, requester FROM user ORDER BY id")).all()
        sessions = connection.execute(text("SELECT count(*) FROM session")).scalar()
    engine.dispose()
    assert [tuple(row) for row in users] == [("frank", 0), ("sam", 0)]
    assert sessions == 1

    downgrade(url, "5b8e1c7d2a94")

    engine = create_db_engine(url)
    columns = [c["name"] for c in inspect(engine).get_columns("user")]
    tables = inspect(engine).get_table_names()
    engine.dispose()
    assert "requester" not in columns
    assert "print_request" not in tables


def test_the_request_pipeline_keeps_existing_requests_submitted(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'requests.db'}"
    upgrade(url, "8be4824dafad")
    engine = create_db_engine(url)
    when = "2026-11-18 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO user (id, username, password_hash, role, requester,"
                " password_changed_at, created_at) VALUES (1, 'sam', 'x', 'viewer', 1, :w, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO print_request (id, requester_id, title, notes, quantity, priority,"
                " status, created_at, updated_at) VALUES (1, 1, 'Lamp', 'here', 1, 'normal',"
                " 'submitted', :w, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO request_history (request_id, kind, user_id, at)"
                " VALUES (1, 'submitted', 1, :w)"
            ),
            {"w": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.begin() as connection:
        status = connection.execute(text("SELECT status FROM print_request")).scalar()
        kinds = connection.execute(text("SELECT kind FROM request_history")).scalars().all()
        # The widened checks take the new statuses and history kind, and nothing else.
        connection.execute(text("UPDATE print_request SET status = 'waiting_on_filament'"))
        connection.execute(
            text(
                "INSERT INTO request_history (request_id, kind, user_id, at)"
                " VALUES (1, 'status_changed', 1, :w)"
            ),
            {"w": when},
        )
    with pytest.raises(IntegrityError), engine.begin() as connection:
        connection.execute(text("UPDATE print_request SET status = 'lost'"))
    engine.dispose()
    assert (status, kinds) == ("submitted", ["submitted"])

    downgrade(url, "8be4824dafad")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        status = connection.execute(text("SELECT status FROM print_request")).scalar()
        kinds = connection.execute(text("SELECT kind FROM request_history")).scalars().all()
    engine.dispose()
    assert (status, kinds) == ("submitted", ["submitted"])


def test_existing_spools_get_net_weight_and_grams_left(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'spools.db'}"
    upgrade(url, "29efdaa213bf")
    engine = create_db_engine(url)
    when = "2026-11-20 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(text("INSERT INTO catalog_brand VALUES ('b', 'Bambu Lab', '[]')"))
        connection.execute(
            text(
                "INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material,"
                " moved_from) VALUES ('f', 'b', 0, 'TPU', 'TPU', '[]')"
            )
        )
        for color in ("one", "two", "same"):
            connection.execute(
                text(
                    "INSERT INTO catalog_variant (uuid, filament_uuid, position, name, color_hex,"
                    " extra_hexes, gradient, discontinued, moved_from)"
                    " VALUES (:c, 'f', 0, :c, 'FF0000', '[]', 0, 0, '[]')"
                ),
                {"c": color},
            )
        for size, color, weight in [
            ("s1", "one", 500.0),
            ("s2", "two", 500.0),
            ("s3", "two", 250),
            ("s4", "same", 750.0),
            ("s5", "same", 750.0),
        ]:
            connection.execute(
                text(
                    "INSERT INTO catalog_size (uuid, variant_uuid, filament_weight, refill,"
                    " discontinued, purchase_links, moved_from)"
                    " VALUES (:s, :c, :w, 0, 0, '[]', '[]')"
                ),
                {"s": size, "c": color, "w": weight},
            )
        # 1: no catalog link; 2: linked by hand to a color with one size; 3: linked by its
        # tag to a color with two weights; 4: to a color with two sizes of one weight.
        for id_, manual, auto in [
            (1, None, None),
            (2, "one", None),
            (3, None, "two"),
            (4, None, "same"),
        ]:
            connection.execute(
                text(
                    "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                    " low_stock_threshold, provisional, created_at, catalog_manual_uuid,"
                    " catalog_auto_uuid) VALUES (:id, 'TPU', 'FF0000FF', 'TPU', 0, 0, :w, :m, :a)"
                ),
                {"id": id_, "w": when, "m": manual, "a": auto},
            )
        spools = [
            # id, product, state, remaining %, tag weight
            (1, 1, "sealed", None, 750),  # sealed, from its tag
            (2, 1, "open", 40, 750),  # open with a remaining %
            (3, 1, "open", None, 750),  # open, no remaining %: unknown
            (4, 2, "sealed", None, None),  # placeholder, its color's only size
            (5, 3, "sealed", None, None),  # placeholder, a color with two sizes
            (6, 1, "open", 50, None),  # seen by the AMS first, no tag
            (7, 1, "empty", 0, 1000),  # empty: unknown
            (8, 1, None, None, 0),  # Unknown state, a tag with no weight
            (9, 4, "sealed", None, None),  # placeholder, two sizes of one weight
        ]
        for id_, product, state, pct, weight in spools:
            connection.execute(
                text(
                    "INSERT INTO spool (id, product_id, state, remaining_pct, created_at)"
                    " VALUES (:id, :p, :s, :pct, :w)"
                ),
                {"id": id_, "p": product, "s": state, "pct": pct, "w": when},
            )
            if weight is not None:
                connection.execute(
                    text(
                        "INSERT INTO tag (uid, spool_id, decoded_json, first_seen_at)"
                        " VALUES (:uid, :id, :json, :w)"
                    ),
                    {
                        "uid": f"{id_:08X}",
                        "id": id_,
                        "json": f'{{"spool_weight_g": {weight}}}',
                        "w": when,
                    },
                )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        rows = connection.execute(
            text("SELECT id, net_weight_g, grams_left_g FROM spool ORDER BY id")
        ).all()
    engine.dispose()
    assert [tuple(row) for row in rows] == [
        (1, 750, 750),
        (2, 750, 300),
        (3, 750, None),
        (4, 500, 500),
        (5, 1000, 1000),
        (6, 1000, 500),
        (7, 1000, None),
        (8, 1000, None),
        (9, 750, 750),
    ]


def test_spools_already_here_count_as_arrived_and_new_ones_do_not(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'arrivals.db'}"
    upgrade(url, "9d41c6b7e2a3")
    engine = create_db_engine(url)
    when = "2026-11-21 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                " low_stock_threshold, provisional, created_at) VALUES (1, 'PLA', '000000FF',"
                " 'Black', 0, 0, :when)"
            ),
            {"when": when},
        )
        connection.execute(
            text("INSERT INTO spool (id, product_id, created_at) VALUES (1, 1, :when)"),
            {"when": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.begin() as connection:
        connection.execute(
            text("INSERT INTO spool (id, product_id, created_at) VALUES (2, 1, :when)"),
            {"when": when},
        )
        counted = connection.execute(
            text("SELECT id, arrival_counted FROM spool ORDER BY id")
        ).all()
        products = connection.execute(text("SELECT from_catalog FROM product")).all()
    engine.dispose()
    assert [tuple(row) for row in counted] == [(1, 1), (2, 0)]
    assert [tuple(row) for row in products] == [(0,)]


def test_the_email_switches_carry_over_as_notification_choices(tmp_path: Path) -> None:
    # Only a switch that was off is stored; one that was on matches the default.
    url = f"sqlite:///{tmp_path / 'switches.db'}"
    upgrade(url, "f643878a99ce")
    engine = create_db_engine(url)
    when = "2026-11-22 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO user (id, username, password_hash, role, password_changed_at,"
                " created_at, email_on_request_change, email_on_new_request) VALUES"
                " (1, 'both_on', 'x', 'admin', :w, :w, 1, 1),"
                " (2, 'changes_off', 'x', 'admin', :w, :w, 0, 1),"
                " (3, 'new_off', 'x', 'admin', :w, :w, 1, 0),"
                " (4, 'both_off', 'x', 'viewer', :w, :w, 0, 0)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO session (token_hash, user_id, created_at, expires_at, last_seen_at)"
                " VALUES (:t, 4, :w, :w, :w)"
            ),
            {"t": "a" * 64, "w": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        choices = connection.execute(
            text('SELECT user_id, kind, channel, "on" FROM notification_choice ORDER BY 1, 2')
        ).all()
        sessions = connection.execute(text("SELECT count(*) FROM session")).scalar()
    columns = [c["name"] for c in inspect(engine).get_columns("user")]
    engine.dispose()
    assert [tuple(row) for row in choices] == [
        (2, "new_photo", "email", 0),
        (2, "request_update", "email", 0),
        (3, "new_request", "email", 0),
        (4, "new_photo", "email", 0),
        (4, "new_request", "email", 0),
        (4, "request_update", "email", 0),
    ]
    assert sessions == 1
    assert not [c for c in columns if c.startswith("email_on_")]

    downgrade(url, "f643878a99ce")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        switches = connection.execute(
            text(
                "SELECT username, email_on_request_change, email_on_new_request FROM user"
                " ORDER BY id"
            )
        ).all()
    tables = inspect(engine).get_table_names()
    engine.dispose()
    assert [tuple(row) for row in switches] == [
        ("both_on", 1, 1),
        ("changes_off", 0, 1),
        ("new_off", 1, 0),
        ("both_off", 0, 0),
    ]
    assert "notification_choice" not in tables


def _seed_products(url: str, products: list[tuple[int, str, str, str | None, str | None]]) -> None:
    # id, color, name, manual link, automatic link
    engine = create_db_engine(url)
    with engine.begin() as connection:
        for id_, color, name, manual, auto in products:
            connection.execute(
                text(
                    "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                    " low_stock_threshold, provisional, created_at, catalog_manual_uuid,"
                    " catalog_auto_uuid) VALUES (:id, 'PLA', :c, :n, 0, 0, :w, :m, :a)"
                ),
                {
                    "id": id_,
                    "c": color,
                    "n": name,
                    "m": manual,
                    "a": auto,
                    "w": "2026-11-24 12:00:00.000000",
                },
            )
    engine.dispose()


def _product_names(url: str) -> list[tuple[int, str]]:
    engine = create_db_engine(url)
    with engine.connect() as connection:
        rows = connection.execute(text("SELECT id, display_name FROM product ORDER BY id")).all()
    engine.dispose()
    return [(row[0], row[1]) for row in rows]


def test_linked_products_with_their_default_name_take_their_catalog_name(
    tmp_path: Path,
) -> None:
    url = f"sqlite:///{tmp_path / 'names.db'}"
    upgrade(url, "72db02de11e5")
    long_line = "PLA " + "Very Long Line " * 7
    engine = create_db_engine(url)
    with engine.begin() as connection:
        connection.execute(text("INSERT INTO catalog_brand VALUES ('b', 'Bambu Lab', '[]')"))
        for line, name in [("basic", "PLA Basic"), ("long", long_line)]:
            connection.execute(
                text(
                    "INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material,"
                    " moved_from) VALUES (:u, 'b', 0, :n, 'PLA', '[]')"
                ),
                {"u": line, "n": name},
            )
        for color, line, name in [
            ("pink", "basic", "Hot Pink"),
            ("black", "basic", "Black"),
            ("sky", "long", "Sky Blue"),
        ]:
            connection.execute(
                text(
                    "INSERT INTO catalog_variant (uuid, filament_uuid, position, name, color_hex,"
                    " extra_hexes, gradient, discontinued, moved_from)"
                    " VALUES (:c, :l, 0, :n, '000000', '[]', 0, 0, '[]')"
                ),
                {"c": color, "l": line, "n": name},
            )
    engine.dispose()
    _seed_products(
        url,
        [
            (1, "FF5C8DFF", "PLA Basic #FF5C8D", None, "pink"),  # linked by its tag
            (2, "FF5C8DFF", "PLA Basic #ff5C8d", "pink", None),  # by hand, hex in mixed case
            (3, "000000FF", "PLA Basic #000000", "black", "pink"),  # the manual link wins
            (4, "FF5C8DFF", "My pink", None, "pink"),  # a typed name
            (5, "FF5C8DFF", "PLA Basic #FF5C8D", None, None),  # no link
            (6, "FF5C8DFF", "PLA Basic #FF5C8D", "gone", "pink"),  # by hand to a dropped color
            (7, "FF5C8DFF", "Pink, not #FF5C8E", None, "pink"),  # another color's hex
            (8, "87CEEBFF", "PLA #87CEEB", None, "sky"),  # a catalog name over 100 characters
        ],
    )

    upgrade(url)

    assert _product_names(url) == [
        (1, "Hot Pink PLA Basic"),
        (2, "Hot Pink PLA Basic"),
        (3, "Black PLA Basic"),
        (4, "My pink"),
        (5, "PLA Basic #FF5C8D"),
        (6, "PLA Basic #FF5C8D"),
        (7, "Pink, not #FF5C8E"),
        (8, ("Sky Blue " + long_line)[:100]),
    ]


def test_with_no_catalog_synced_the_rename_changes_nothing(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'unsynced.db'}"
    upgrade(url, "72db02de11e5")
    _seed_products(
        url,
        [
            (1, "FF5C8DFF", "PLA Basic #FF5C8D", None, "pink"),
            (2, "FF5C8DFF", "PLA Basic #FF5C8D", "pink", None),
        ],
    )

    upgrade(url)

    assert _product_names(url) == [(1, "PLA Basic #FF5C8D"), (2, "PLA Basic #FF5C8D")]


def test_requests_and_uploads_saved_before_model_details_have_none(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'details.db'}"
    upgrade(url, "e41f7a2c9b63")
    engine = create_db_engine(url)
    when = "2026-11-28 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO user (id, username, password_hash, role, requester,"
                " password_changed_at, created_at) VALUES (1, 'sam', 'x', 'viewer', 1, :w, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO print_request (id, requester_id, title, notes, quantity, priority,"
                " status, file_kind, created_at, updated_at) VALUES (1, 1, 'Lamp', '', 1,"
                " 'normal', 'submitted', '3mf', :w, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO request_upload (id, user_id, stored_name, file_name, size, sha256,"
                " kind, created_at) VALUES ('0123456789abcdef0123456789abcdef', 1, 'abc',"
                " 'lamp.3mf', 10, 'x', '3mf', :w)"
            ),
            {"w": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.begin() as connection:
        before = (
            connection.execute(text("SELECT model_details FROM print_request")).scalar(),
            connection.execute(text("SELECT model_details FROM request_upload")).scalar(),
        )
        connection.execute(text("""UPDATE print_request SET model_details = '{"sliced": true}'"""))
        saved = connection.execute(text("SELECT model_details FROM print_request")).scalar()
    engine.dispose()
    assert before == (None, None)
    assert saved == '{"sliced": true}'

    downgrade(url, "e41f7a2c9b63")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        titles = connection.execute(text("SELECT title FROM print_request")).scalars().all()
        uploads = connection.execute(text("SELECT file_name FROM request_upload")).scalars().all()
        columns = {c["name"] for c in inspect(connection).get_columns("print_request")}
    engine.dispose()
    assert (titles, uploads) == (["Lamp"], ["lamp.3mf"])
    assert "model_details" not in columns


def test_choices_saved_before_assignments_are_unassigned(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'assignments.db'}"
    upgrade(url, "b2de9ef034fb")
    engine = create_db_engine(url)
    when = "2026-11-28 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO user (id, username, password_hash, role, requester,"
                " password_changed_at, created_at) VALUES (1, 'sam', 'x', 'viewer', 1, :w, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO print_request (id, requester_id, title, notes, quantity, priority,"
                " status, created_at, updated_at) VALUES (1, 1, 'Lamp', 'here', 1, 'normal',"
                " 'submitted', :w, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text(
                "INSERT INTO filament_choice (id, request_id, position, catalog_uuid, note)"
                " VALUES (1, 1, 0, 'var-black', '')"
            )
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.begin() as connection:
        before = connection.execute(text("SELECT model_filament FROM filament_choice")).scalar()
        connection.execute(text("UPDATE filament_choice SET model_filament = 2"))
        saved = connection.execute(text("SELECT model_filament FROM filament_choice")).scalar()
    engine.dispose()
    assert (before, saved) == (None, 2)

    downgrade(url, "b2de9ef034fb")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        kept = connection.execute(text("SELECT catalog_uuid FROM filament_choice")).scalars().all()
        columns = {c["name"] for c in inspect(connection).get_columns("filament_choice")}
    engine.dispose()
    assert kept == ["var-black"]
    assert "model_filament" not in columns


def test_events_saved_before_machine_token_references_are_not_backfilled(
    tmp_path: Path,
) -> None:
    url = f"sqlite:///{tmp_path / 'token_events.db'}"
    upgrade(url, "16f06cee02a8")
    engine = create_db_engine(url)
    when = "2026-11-29 12:00:00.000000"
    received, undo = "0" * 31 + "1", "0" * 31 + "2"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                " low_stock_threshold, provisional, created_at)"
                " VALUES (1, 'PLA', 'FF0000FF', 'PLA', 0, 0, :w)"
            ),
            {"w": when},
        )
        connection.execute(
            text("INSERT INTO spool (id, product_id, created_at) VALUES (1, 1, :w)"), {"w": when}
        )
        connection.execute(
            text(
                "INSERT INTO machine_token (id, name, role, token_hash, created_at)"
                " VALUES (1, 'Kitchen HA', 'editor', 'h', :w)"
            ),
            {"w": when},
        )
        # A token's Received, then its undo, made before tokens were recorded.
        for id_, kind, reverted_by in [(undo, "revert", None), (received, "received", undo)]:
            connection.execute(
                text(
                    "INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at,"
                    " flagged, reverted_by) VALUES (:id, 1, :t, 'ui', :w, :w, 0, :r)"
                ),
                {"id": id_, "t": kind, "w": when, "r": reverted_by},
            )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.begin() as connection:
        before = connection.execute(
            text(
                "SELECT type, source, user_id, machine_token_id, reverted_by FROM event ORDER BY id"
            )
        ).all()
        connection.execute(
            text(
                "INSERT INTO event (id, spool_id, type, source, machine_token_id, occurred_at,"
                " recorded_at, flagged) VALUES (:id, 1, 'opened', 'machine_token', 1, :w, :w, 0)"
            ),
            {"id": "0" * 31 + "3", "w": when},
        )
    engine.dispose()
    assert [tuple(row) for row in before] == [
        ("received", "ui", None, None, undo),
        ("revert", "ui", None, None, None),
    ]

    downgrade(url, "16f06cee02a8")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        kept = connection.execute(text("SELECT type, source FROM event ORDER BY id")).all()
        columns = {c["name"] for c in inspect(connection).get_columns("event")}
    engine.dispose()
    assert [tuple(row) for row in kept] == [
        ("received", "ui"),
        ("revert", "ui"),
        ("opened", "ui"),
    ]
    assert "machine_token_id" not in columns


# The records besides events that a machine token's write leaves with no user, each with its
# machine token reference (#341).
TOKEN_REFERENCES = {
    ("request_history", "machine_token_id"),
    ("shopping_history", "machine_token_id"),
    ("shopping_hand_reason", "machine_token_id"),
    ("shopping_suggestion", "suggested_by_token_id"),
    ("shopping_suggestion", "decided_by_token_id"),
    ("event", "reviewed_by_token_id"),
    ("machine_token", "created_by_token_id"),
    ("possible_duplicate", "decided_by_token_id"),
    ("setting", "updated_by_token_id"),
}


def _token_references(engine: Engine) -> set[tuple[str, str]]:
    with engine.connect() as connection:
        inspector = inspect(connection)
        found = {
            (table, key["constrained_columns"][0])
            for table in inspector.get_table_names()
            for key in inspector.get_foreign_keys(table)
            if key["referred_table"] == "machine_token"
        }
    return found - {("event", "machine_token_id")}


def test_records_saved_before_machine_token_references_are_not_backfilled(
    tmp_path: Path,
) -> None:
    url = f"sqlite:///{tmp_path / 'token_records.db'}"
    upgrade(url, "16f06cee02a8")
    engine = create_db_engine(url)
    when = "2026-11-29 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                " low_stock_threshold, provisional, created_at, catalog_manual_uuid)"
                " VALUES (1, 'PLA', 'FF0000FF', 'PLA', 0, 0, :w, 'var-jade')"
            ),
            {"w": when},
        )
        # A token's hand reason and manual link, made before tokens were recorded.
        connection.execute(
            text(
                "INSERT INTO shopping_hand_reason (id, product_id, spools, at) VALUES (1, 1, 2, :w)"
            ),
            {"w": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    references = _token_references(engine)
    with engine.connect() as connection:
        reason = connection.execute(
            text("SELECT spools, user_id, machine_token_id FROM shopping_hand_reason")
        ).one()
        link = connection.execute(
            text("SELECT catalog_manual_uuid, catalog_manual_token_id FROM product")
        ).one()
    engine.dispose()
    assert references == TOKEN_REFERENCES
    assert tuple(reason) == (2, None, None)
    assert tuple(link) == ("var-jade", None)

    downgrade(url, "16f06cee02a8")

    engine = create_db_engine(url)
    references = _token_references(engine)
    with engine.connect() as connection:
        kept = connection.execute(text("SELECT spools FROM shopping_hand_reason")).all()
        columns = {c["name"] for c in inspect(connection).get_columns("product")}
    engine.dispose()
    assert references == set()
    assert [tuple(row) for row in kept] == [(2,)]
    assert "catalog_manual_token_id" not in columns


def test_spools_already_here_have_not_notified_nearly_out(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'nearly_out_notified.db'}"
    upgrade(url, "3025242411e7")
    engine = create_db_engine(url)
    when = "2026-11-30 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                " low_stock_threshold, provisional, created_at) VALUES (1, 'PLA', '000000FF',"
                " 'Black', 0, 0, :when)"
            ),
            {"when": when},
        )
        connection.execute(
            text(
                "INSERT INTO spool (id, product_id, remaining_pct, created_at)"
                " VALUES (1, 1, 10, :when)"
            ),
            {"when": when},
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        spools = connection.execute(
            text("SELECT id, remaining_pct, nearly_out_notified_at FROM spool")
        ).all()
    engine.dispose()
    assert [tuple(row) for row in spools] == [(1, 10, None)]

    downgrade(url, "3025242411e7")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        kept = connection.execute(text("SELECT id, remaining_pct FROM spool")).all()
        columns = {c["name"] for c in inspect(connection).get_columns("spool")}
    engine.dispose()
    assert [tuple(row) for row in kept] == [(1, 10)]
    assert "nearly_out_notified_at" not in columns


def test_existing_products_get_an_almost_gone_pct_of_5_or_off_at_a_nearly_out_of_5_or_less(
    tmp_path: Path,
) -> None:
    url = f"sqlite:///{tmp_path / 'almost_gone.db'}"
    upgrade(url, "3103bc16a0c9")
    engine = create_db_engine(url)
    with engine.begin() as connection:
        for product_id, nearly_out_pct in ((1, 30), (2, 6), (3, 5), (4, 0)):
            connection.execute(
                text(
                    "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                    " low_stock_threshold, nearly_out_pct, provisional, created_at)"
                    " VALUES (:id, 'PLA', 'FF0000FF', 'PLA', 0, :pct, 0, :w)"
                ),
                {"id": product_id, "pct": nearly_out_pct, "w": "2026-12-01 12:00:00.000000"},
            )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        pcts = connection.execute(
            text("SELECT nearly_out_pct, almost_gone_pct FROM product ORDER BY id")
        ).all()
    engine.dispose()
    assert [tuple(row) for row in pcts] == [(30, 5), (6, 5), (5, 0), (0, 0)]

    downgrade(url, "3103bc16a0c9")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        columns = {c["name"] for c in inspect(connection).get_columns("product")}
        kept = connection.execute(text("SELECT nearly_out_pct FROM product ORDER BY id")).all()
    engine.dispose()
    assert "almost_gone_pct" not in columns
    assert [row[0] for row in kept] == [30, 6, 5, 0]


def test_spools_already_here_have_not_notified_almost_gone_and_it_can_be_chosen(
    tmp_path: Path,
) -> None:
    url = f"sqlite:///{tmp_path / 'almost_gone_notified.db'}"
    upgrade(url, "a7c3e95d10f4")
    engine = create_db_engine(url)
    when = "2026-12-01 12:00:00.000000"
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO product (id, filament_type, color_rgba, display_name,"
                " low_stock_threshold, provisional, created_at) VALUES (1, 'PLA', '000000FF',"
                " 'Black', 0, 0, :when)"
            ),
            {"when": when},
        )
        connection.execute(
            text(
                "INSERT INTO spool (id, product_id, remaining_pct, nearly_out_notified_at,"
                " created_at) VALUES (1, 1, 4, :when, :when)"
            ),
            {"when": when},
        )
        connection.execute(
            text(
                "INSERT INTO user (id, username, password_hash, role, password_changed_at,"
                " created_at) VALUES (1, 'frank', 'x', 'admin', :when, :when)"
            ),
            {"when": when},
        )
        connection.execute(
            text(
                'INSERT INTO notification_choice (user_id, kind, channel, "on")'
                " VALUES (1, 'nearly_out', 'phone', 0)"
            )
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.begin() as connection:
        spools = connection.execute(
            text("SELECT id, remaining_pct, almost_gone_notified_at FROM spool")
        ).all()
        connection.execute(
            text(
                'INSERT INTO notification_choice (user_id, kind, channel, "on")'
                " VALUES (1, 'almost_gone', 'phone', 0)"
            )
        )
    engine.dispose()
    assert [tuple(row) for row in spools] == [(1, 4, None)]

    downgrade(url, "a7c3e95d10f4")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        choices = connection.execute(text("SELECT kind FROM notification_choice")).all()
        columns = {c["name"] for c in inspect(connection).get_columns("spool")}
    engine.dispose()
    assert [tuple(row) for row in choices] == [("nearly_out",)]
    assert "almost_gone_notified_at" not in columns
    assert "nearly_out_notified_at" in columns


def test_print_jobs_already_here_have_no_person_and_keep_their_slots(tmp_path: Path) -> None:
    url = f"sqlite:///{tmp_path / 'job_person.db'}"
    upgrade(url, "8f1d3c6a2b57")
    engine = create_db_engine(url)
    with engine.begin() as connection:
        connection.execute(
            text(
                "INSERT INTO print_job (id, printer_name, task_id, name, started_at,"
                " result_corrected) VALUES (1, 'P1S', 't1', 'Clip', :when, 0)"
            ),
            {"when": "2026-12-01 12:00:00.000000"},
        )
        connection.execute(
            text(
                "INSERT INTO print_job_slot (id, print_job_id, ams_index, tray_index, applied_g)"
                " VALUES (1, 1, 0, 0, 0)"
            )
        )
    engine.dispose()

    upgrade(url)

    engine = create_db_engine(url)
    with engine.connect() as connection:
        jobs = connection.execute(
            text("SELECT id, person_id, person_by_id, person_at FROM print_job")
        ).all()
        slots = connection.execute(text("SELECT id, print_job_id FROM print_job_slot")).all()
    engine.dispose()
    assert [tuple(row) for row in jobs] == [(1, None, None, None)]
    # Copying print_job to add its foreign keys deletes no slot.
    assert [tuple(row) for row in slots] == [(1, 1)]

    downgrade(url, "8f1d3c6a2b57")

    engine = create_db_engine(url)
    with engine.connect() as connection:
        slots = connection.execute(text("SELECT id, print_job_id FROM print_job_slot")).all()
        columns = {c["name"] for c in inspect(connection).get_columns("print_job")}
    engine.dispose()
    assert [tuple(row) for row in slots] == [(1, 1)]
    assert "person_id" not in columns
