"""Read the print job out of a Bambu printer's report messages.

Reports are deltas: after the first full report, each `push_status` carries only what
changed, so `JobView` merges every message into a running view, as `AmsView` does for the
AMS. A new job starts with a `project_file` command carrying its new `task_id`, then
`gcode_state` goes PREPARE, RUNNING (PAUSE and back), and ends FINISH or FAILED. Bambu
keeps reporting the ended state until the next job starts. Messages come from the network,
so anything malformed is skipped, never raised.

The fields, as captured from a P1S (#351):

    {"print": {"gcode_state": "RUNNING", "task_id": "1503548827", "subtask_name": "Clip",
      "mc_percent": 78, "mc_remaining_time": 2, "layer_num": 18, "total_layer_num": 40,
      "ams": {"tray_now": "0"}}}
"""

from dataclasses import dataclass
from typing import Any, NamedTuple

from rollcall.printer.report import AMS_UNITS, HT_FIRST, HT_UNITS, TRAYS_PER_UNIT

# The printer's `gcode_state`, and how RollCall names it.
STATES = {
    "PREPARE": "preparing",
    "RUNNING": "printing",
    "PAUSE": "paused",
    "FINISH": "finished",
    "FAILED": "failed",
}
RUNNING_STATES = frozenset({"preparing", "printing", "paused"})
ENDED_STATES = frozenset({"finished", "failed"})
JOB_FIELDS = {
    "gcode_state": str,
    "task_id": str,
    "subtask_name": str,
    "mc_percent": int,
    "mc_remaining_time": int,
    "layer_num": int,
    "total_layer_num": int,
}
TASK_ID_MAX = 64
NAME_MAX = 255


class AmsSlot(NamedTuple):
    """An AMS slot: `ams_index` 0-3 for AMS 1 to 4, 128 and up for an AMS HT;
    `tray_index` 0-based."""

    ams_index: int
    tray_index: int


@dataclass(frozen=True)
class JobReport:
    """The printer's job as last reported. Everything may be unknown."""

    task_id: str | None
    # preparing, printing, paused, finished or failed; None for anything else (such as IDLE).
    state: str | None
    name: str | None
    # 0 to 100; None before the first layer, when the printer's own figure is not progress.
    percent: int | None
    layer: int | None
    total_layers: int | None
    remaining_minutes: int | None
    # The AMS slot in use.
    slot: AmsSlot | None
    # The last progress reported while this job ran, kept for its end: the printer resets
    # its percent to 0 just after a stop. None when the link didn't see it run.
    progress: int | None = None

    @property
    def running(self) -> bool:
        return self.state in RUNNING_STATES

    @property
    def ended(self) -> bool:
        return self.state in ENDED_STATES


def tray_now_slot(value: object) -> AmsSlot | None:
    """The AMS slot `tray_now` points at: 0 to 15 for AMS 1 to 4 slots 1 to 4, 128 and up
    for an AMS HT. 254 is the external spool and 255 none, which are not AMS slots."""
    number = _int(value)
    if number is None:
        return None
    if 0 <= number < AMS_UNITS * TRAYS_PER_UNIT:
        return AmsSlot(*divmod(number, TRAYS_PER_UNIT))
    if HT_FIRST <= number < HT_FIRST + HT_UNITS:
        return AmsSlot(number, 0)
    return None


class JobView:
    """The merged state of one printer's print job."""

    def __init__(self) -> None:
        self._fields: dict[str, Any] = {}
        # The task last seen running with a progress, and that progress.
        self._progress: tuple[str | None, int] | None = None

    def apply(self, message: object) -> bool:
        """Merge one report message. Returns whether it changed anything about the job."""
        report = message.get("print") if isinstance(message, dict) else None
        if not isinstance(report, dict):
            return False
        changed = False
        for name, kind in JOB_FIELDS.items():
            if name not in report:
                continue
            value = _str(report[name]) if kind is str else _int(report[name])
            if value is not None and self._fields.get(name) != value:
                self._fields[name] = value
                changed = True
        ams = report.get("ams")
        if isinstance(ams, dict) and "tray_now" in ams:
            slot = tray_now_slot(ams["tray_now"])
            if self._fields.get("slot", ()) != slot:
                self._fields["slot"] = slot
                changed = True
        running = self.report()
        if running is not None and running.running and running.percent is not None:
            self._progress = (running.task_id, running.percent)
        return changed

    def report(self) -> JobReport | None:
        """The job as last reported, or None before any job field."""
        fields = self._fields
        if not fields:
            return None
        state = STATES.get(fields.get("gcode_state", ""))
        task_id = fields.get("task_id")
        layer = fields.get("layer_num")
        percent = fields.get("mc_percent")
        if state == "preparing" or (state in RUNNING_STATES and not layer):
            percent = None
        task_id = task_id[:TASK_ID_MAX] if task_id else None
        progress = self._progress
        return JobReport(
            task_id=task_id,
            state=state,
            name=fields["subtask_name"][:NAME_MAX] if fields.get("subtask_name") else None,
            percent=percent if percent is None or 0 <= percent <= 100 else None,
            layer=layer,
            total_layers=fields.get("total_layer_num"),
            remaining_minutes=fields.get("mc_remaining_time"),
            slot=fields.get("slot"),
            progress=progress[1] if progress is not None and progress[0] == task_id else None,
        )


def _str(value: object) -> str | None:
    if not isinstance(value, str):
        return None
    value = value.strip()
    return value or None


def _int(value: object) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value if -1 <= value <= 10_000_000 else None
    if isinstance(value, str) and value.strip().isdigit() and len(value.strip()) <= 8:
        return int(value)
    return None
