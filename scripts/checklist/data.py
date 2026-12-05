"""The checklist's data (docs/checklist.toml) and its step text (docs/checklist.md)."""

import re
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

FLAVORS = {
    "either": "either",
    "both": "google, foss",
    "google": "google",
    "foss": "foss",
    "browser": "browser",
}


class DataError(Exception):
    """The checklist's data or its step text is wrong, or doesn't match the tags given."""


# A step in checklist.md: its id, its flavor mark (none on a retired step), then its text.
STEP_LINE = re.compile(r"^(\d+)\. (?:`\[(\w+)\]` )?(.*)$")


@dataclass(frozen=True)
class Step:
    id: int
    flavor: str
    # Triggers of its own: the step is in scope only on a full run or when one of these fires,
    # whatever its section's triggers do. None means its section's triggers.
    only: dict | None = None
    # One flavor per release, alternating (docs/releasing.md, Checklist): the one it didn't run on
    # in the previous release's record, or both on a full run or when a trigger in `both` fires.
    alternate: bool = False
    both: dict | None = None


@dataclass(frozen=True)
class Section:
    name: str
    triggers: dict
    steps: list[Step] = field(default_factory=list)


@dataclass(frozen=True)
class Checklist:
    changes: list[str]
    always: list[int]
    every_candidate: list[int]
    # The live steps' ids in the order the record lists them.
    run_order: list[int]
    shared_web: dict
    trigger_nothing: dict
    full_run: list[dict]
    sections: list[Section]

    def steps(self) -> list[Step]:
        return [step for section in self.sections for step in section.steps]


def load(path: Path) -> Checklist:
    name = Path(*path.parts[-2:])
    try:
        raw = tomllib.loads(path.read_text())
    except tomllib.TOMLDecodeError as error:
        raise DataError(f"{name} is not valid TOML: {error}") from None
    try:
        return _checklist(raw)
    except KeyError as error:
        raise DataError(f"{name} has no {error.args[0]!r}") from None


def _checklist(raw: dict) -> Checklist:
    sections = []
    for entry in raw["sections"]:
        steps = [_step(int(key), value) for key, value in entry.get("steps", {}).items()]
        triggers = {key: value for key, value in entry.items() if key not in ("name", "steps")}
        sections.append(Section(entry["name"], triggers, steps))
    return Checklist(
        changes=raw["changes"],
        always=raw["always"],
        every_candidate=raw.get("every_candidate", []),
        run_order=raw["run_order"],
        shared_web=raw.get("shared_web", {}),
        trigger_nothing=raw.get("trigger_nothing", {}),
        full_run=raw.get("full_run", []),
        sections=sections,
    )


def _step(step_id: int, value: str | dict) -> Step:
    if isinstance(value, str):
        return Step(step_id, value)
    own = ("flavor", "alternate", "both")
    only = {key: patterns for key, patterns in value.items() if key not in own}
    return Step(
        step_id, value["flavor"], only or None, value.get("alternate", False), value.get("both")
    )


@dataclass(frozen=True)
class StepText:
    flavor: str | None
    text: str


def step_texts(path: Path) -> dict[int, StepText]:
    """Each step in checklist.md by its id: its flavor mark and its text without the mark."""
    texts = {}
    for line in path.read_text().splitlines():
        match = STEP_LINE.match(line)
        if match:
            texts[int(match[1])] = StepText(match[2], match[3])
    return texts
