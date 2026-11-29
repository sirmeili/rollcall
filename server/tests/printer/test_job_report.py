"""The print job as merged from report messages: what comes from the network is skipped
when malformed, never raised."""

import pytest

from rollcall.printer.job_report import JobView, tray_now_slot


@pytest.mark.parametrize(
    ("value", "slot"),
    [
        ("0", (0, 0)),
        ("5", (1, 1)),
        (15, (3, 3)),
        ("128", (128, 0)),
        ("254", None),  # the external spool
        ("255", None),  # none
        ("16", None),
        ("-1", None),
        (True, None),
        ("abc", None),
        (None, None),
    ],
)
def test_tray_now_names_an_ams_slot(value: object, slot: tuple[int, int] | None) -> None:
    assert tray_now_slot(value) == slot


@pytest.mark.parametrize(
    "message",
    [None, [], "text", {"print": "text"}, {"pushing": {"command": "pushall"}}, {"print": {}}],
)
def test_a_message_without_a_job_changes_nothing(message: object) -> None:
    view = JobView()

    assert view.apply(message) is False
    assert view.report() is None


def test_malformed_fields_are_skipped() -> None:
    view = JobView()
    view.apply(
        {
            "print": {
                "gcode_state": "RUNNING",
                "task_id": "1503548827",
                "subtask_name": "Clip",
                "layer_num": "7",
                "mc_percent": 70,
                "mc_remaining_time": 3,
            }
        }
    )

    changed = view.apply(
        {
            "print": {
                "gcode_state": 7,
                "task_id": "   ",
                "subtask_name": ["x"],
                "layer_num": True,
                "mc_percent": 10**9,
                "mc_remaining_time": "lots",
                "ams": "none",
            }
        }
    )

    assert changed is False
    report = view.report()
    assert report is not None
    assert (report.state, report.task_id, report.name) == ("printing", "1503548827", "Clip")
    assert (report.layer, report.percent, report.remaining_minutes) == (7, 70, 3)


def test_an_unknown_state_is_no_state_and_a_percent_out_of_range_is_unknown() -> None:
    view = JobView()
    view.apply({"print": {"gcode_state": "IDLE", "mc_percent": 101, "layer_num": 3}})

    report = view.report()
    assert report is not None
    assert (report.state, report.running, report.ended, report.percent) == (
        None,
        False,
        False,
        None,
    )


def test_long_names_and_task_ids_are_cut_to_fit() -> None:
    view = JobView()
    view.apply(
        {"print": {"gcode_state": "RUNNING", "task_id": "9" * 100, "subtask_name": "n" * 300}}
    )

    report = view.report()
    assert report is not None
    assert (len(report.task_id or ""), len(report.name or "")) == (64, 255)
