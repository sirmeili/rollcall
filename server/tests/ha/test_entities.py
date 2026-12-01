import json

import pytest

from rollcall.domain.enums import Priority, RequestStatus
from rollcall.ha.entities import (
    AVAILABILITY_TOPIC,
    LOW_STOCK_TOPIC,
    TOTALS_TOPIC,
    birth_topic,
    changes,
    is_owned,
    messages,
    owned_topics,
)
from rollcall.ha.snapshot import PrinterRequest, ProductState, Snapshot
from rollcall.services.job_requests import JobRequest, RequestProgress

BLACK = ProductState(7, "Black PLA Basic", "PLA", "000000ff", 1, 2, True, 2, on_order=3)
WHITE = ProductState(8, "White PETG", "PETG", "FFFFFFFF", 4, 0, False, 1, on_order=0)
SNAPSHOT = Snapshot((BLACK, WHITE), total_sealed=5, total_open=2, in_review=3)


def config(out: dict[str, str], topic: str) -> dict[str, object]:
    return json.loads(out[topic])


def test_one_device_with_five_entities() -> None:
    out = messages(SNAPSHOT, "homeassistant")

    configs = sorted(t for t in out if t.endswith("/config"))
    assert configs == [
        "homeassistant/binary_sensor/rollcall/low_filament/config",
        "homeassistant/sensor/rollcall/in_review/config",
        "homeassistant/sensor/rollcall/total_open/config",
        "homeassistant/sensor/rollcall/total_sealed/config",
        "homeassistant/sensor/rollcall/total_spools/config",
    ]
    for topic in configs:
        entity = config(out, topic)
        assert entity["device"] == config(out, configs[0])["device"]
        assert entity["availability_topic"] == AVAILABILITY_TOPIC
        assert str(entity["unique_id"]).startswith("rollcall_")


def test_totals() -> None:
    out = messages(SNAPSHOT, "homeassistant")

    names = {
        key: config(out, f"homeassistant/sensor/rollcall/{key}/config")["name"]
        for key in ("total_spools", "total_open", "total_sealed", "in_review")
    }
    assert names == {
        "total_spools": "Total spools",
        "total_open": "Total open",
        "total_sealed": "Total sealed",
        "in_review": "Items in review",
    }
    spools = config(out, "homeassistant/sensor/rollcall/total_spools/config")
    assert spools["state_topic"] == TOTALS_TOPIC
    assert spools["value_template"] == "{{ value_json.spools }}"
    assert json.loads(out[TOTALS_TOPIC]) == {"spools": 7, "open": 2, "sealed": 5, "in_review": 3}


def test_low_filament_is_on_and_lists_the_low_products() -> None:
    out = messages(SNAPSHOT, "homeassistant")

    low = config(out, "homeassistant/binary_sensor/rollcall/low_filament/config")
    assert low["name"] == "Low filament"
    assert low["state_topic"] == low["json_attributes_topic"] == LOW_STOCK_TOPIC
    assert low["device_class"] == "problem"
    assert json.loads(out[LOW_STOCK_TOPIC]) == {
        "low": True,
        "count": 1,
        "products": [
            {
                "name": "Black PLA Basic",
                "filament_type": "PLA",
                "color": "#000000",
                "sealed": 1,
                "threshold": 2,
                "on_order": 3,
            }
        ],
    }


def test_low_filament_is_off_when_nothing_is_low() -> None:
    out = messages(Snapshot((WHITE,), 4, 0, 0), "homeassistant")
    assert json.loads(out[LOW_STOCK_TOPIC]) == {"low": False, "count": 0, "products": []}


def test_messages_are_stable_for_the_same_snapshot() -> None:
    assert messages(SNAPSHOT, "ha") == messages(SNAPSHOT, "ha")
    assert all(t.startswith(("ha/", "rollcall/")) for t in messages(SNAPSHOT, "ha"))


def test_changes_send_configs_first_and_remove_configs_last() -> None:
    before = {"a/state": "1", "p/sensor/x/config": "c", "gone/state": "s", "p/gone/config": "g"}
    after = {"a/state": "2", "p/sensor/x/config": "c", "p/new/config": "n", "b/state": "b"}

    assert changes(before, after) == [
        ("p/new/config", "n"),
        ("a/state", "2"),
        ("b/state", "b"),
        ("gone/state", ""),
        ("p/gone/config", ""),
    ]
    assert changes(after, after) == []


@pytest.mark.parametrize(
    ("topic", "owned"),
    [
        ("homeassistant/sensor/rollcall/product_1_sealed/config", True),
        ("homeassistant/binary_sensor/rollcall/low_filament/config", True),
        ("rollcall/product/1", True),
        ("homeassistant/sensor/other_app/x/config", False),
        ("homeassistant/sensor/rollcall/x/state", False),
        ("homeassistant/status", False),
        ("ha/sensor/rollcall/x/config", False),
        # The old node, from before the rename, so its retained messages are cleared.
        ("homeassistant/sensor/filament_tracker/total_spools/config", True),
        ("filament_tracker/status", True),
        ("homeassistant/sensor/filament_tracker/x/state", False),
    ],
)
def test_knows_which_topics_are_its_own(topic: str, owned: bool) -> None:
    assert is_owned(topic, "homeassistant") is owned


def test_owned_topics_with_a_longer_prefix() -> None:
    assert owned_topics("my/ha") == [
        "my/ha/+/rollcall/+/config",
        "rollcall/#",
        "my/ha/+/filament_tracker/+/config",
        "filament_tracker/#",
    ]
    assert is_owned("my/ha/sensor/rollcall/x/config", "my/ha")
    assert not is_owned("my/sensor/rollcall/x/config", "my/ha")
    assert is_owned("my/ha/sensor/filament_tracker/x/config", "my/ha")


def test_home_assistant_announces_itself_on_the_prefix_status_topic() -> None:
    assert birth_topic("homeassistant") == "homeassistant/status"


# One sensor per printer naming the request being printed (#357).
LAMP = JobRequest(
    id=12,
    title="Lithophane lamp shade",
    progress=RequestProgress(finished=1, failed=0, job_count=3),
    requester="Sam Smith",
    priority=Priority.URGENT,
    status=RequestStatus.PRINTING,
)
PRINTING = Snapshot(
    (),
    0,
    0,
    0,
    printers=(
        PrinterRequest(3, "P1S", LAMP, "https://rollcall.example/requests/12"),
        PrinterRequest(4, "X1C"),
    ),
)
P1S_CONFIG = "homeassistant/sensor/rollcall/printer_3_request/config"
X1C_CONFIG = "homeassistant/sensor/rollcall/printer_4_request/config"


def test_each_printer_has_a_request_sensor() -> None:
    out = messages(PRINTING, "homeassistant")

    p1s = config(out, P1S_CONFIG)
    totals = config(out, "homeassistant/sensor/rollcall/total_spools/config")
    assert p1s["name"] == "P1S request"
    assert p1s["unique_id"] == "rollcall_printer_3_request"
    assert p1s["device"] == totals["device"]
    assert p1s["availability_topic"] == AVAILABILITY_TOPIC
    assert p1s["state_topic"] == p1s["json_attributes_topic"] == "rollcall/printer/3/request"
    assert p1s["value_template"] == "{{ value_json.state }}"
    assert p1s["json_attributes_template"] == "{{ value_json.attributes | tojson }}"
    assert config(out, X1C_CONFIG)["name"] == "X1C request"


def test_the_request_sensor_names_the_request_being_printed() -> None:
    out = messages(PRINTING, "homeassistant")

    assert json.loads(out["rollcall/printer/3/request"]) == {
        "state": "Lithophane lamp shade",
        "attributes": {
            "requester": "Sam Smith",
            "progress": "1 of 3 printed",
            "priority": "urgent",
            "url": "https://rollcall.example/requests/12",
        },
    }


def test_the_request_sensor_is_none_while_nothing_for_a_request_prints() -> None:
    out = messages(PRINTING, "homeassistant")

    assert json.loads(out["rollcall/printer/4/request"]) == {
        "state": "None",
        "attributes": {"requester": None, "progress": None, "priority": None, "url": None},
    }


def test_a_removed_printer_loses_its_request_sensor() -> None:
    before = messages(PRINTING, "homeassistant")
    after = messages(Snapshot((), 0, 0, 0, printers=PRINTING.printers[:1]), "homeassistant")

    removed = [topic for topic, payload in changes(before, after) if payload == ""]
    assert removed == ["rollcall/printer/4/request", X1C_CONFIG]
