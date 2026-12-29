"""The real checklist data (docs/checklist.toml) agrees with the checklist (docs/checklist.md)."""

import re
import tomllib
from pathlib import Path

DOCS = Path(__file__).resolve().parents[2] / "docs"
# A row of checklist.md's Run order table: the group's letter, then its steps.
GROUP = re.compile(r"^\| [A-Z] \| ([\d, ]+) \|", re.MULTILINE)
STEP = re.compile(r"^(\d+)\. (?:`\[(\w+)\]` )?(.*)$", re.MULTILINE)


def problems(data: str, checklist: str) -> list[str]:
    """What the data file gets wrong about the checklist, read independently of the script."""
    raw = tomllib.loads(data)
    marks = {int(n): mark for n, mark, _ in STEP.findall(checklist)}
    retired = {int(n) for n, _, text in STEP.findall(checklist) if text.startswith("Retired")}
    found = []
    in_sections: dict[int, str] = {}
    for section in raw["sections"]:
        for key, value in section.get("steps", {}).items():
            step = int(key)
            flavor = value if isinstance(value, str) else value["flavor"]
            if step in in_sections:
                found.append(f"step {step} is in {in_sections[step]} and {section['name']}")
            in_sections[step] = section["name"]
            if step not in marks:
                found.append(f"step {step} is not in checklist.md")
            elif step in retired:
                found.append(f"retired step {step} is in {section['name']}")
            elif marks[step] != flavor:
                found.append(f"step {step} is [{flavor}] here but [{marks[step]}] in checklist.md")
    for step in raw["always"]:
        if step in retired:
            found.append(f"retired step {step} is on the Always list")
        elif step not in in_sections:
            found.append(f"Always step {step} is in no section")
    for step in raw.get("every_candidate", []):
        if step in retired:
            found.append(f"retired step {step} is on the every-candidate list")
        elif step not in in_sections:
            found.append(f"every-candidate step {step} is in no section")
    for step in sorted(set(marks) - retired - set(in_sections)):
        found.append(f"live step {step} is in no section")
    run_order = raw.get("run_order", [])
    for step in sorted({s for s in run_order if run_order.count(s) > 1}):
        found.append(f"step {step} is in the run order twice")
    for step in sorted(set(run_order) & retired):
        found.append(f"retired step {step} is in the run order")
    for step in sorted(set(run_order) - set(marks)):
        found.append(f"run order step {step} is not in checklist.md")
    for step in sorted(set(marks) - retired - set(run_order)):
        found.append(f"live step {step} is not in the run order")
    return found


def test_the_data_file_agrees_with_the_checklist() -> None:
    data = (DOCS / "checklist.toml").read_text()
    checklist = (DOCS / "checklist.md").read_text()

    assert problems(data, checklist) == []


def test_the_run_order_table_lists_the_run_order() -> None:
    raw = tomllib.loads((DOCS / "checklist.toml").read_text())
    groups = GROUP.findall((DOCS / "checklist.md").read_text(encoding="utf-8"))

    assert [int(step) for group in groups for step in group.split(",")] == raw["run_order"]


def test_the_fresh_install_runs_last() -> None:
    raw = tomllib.loads((DOCS / "checklist.toml").read_text())

    assert raw["run_order"][-1] == 65


CHECKLIST = """\
1. `[either]` Pair.
2. `[both]` Swap flavors.
3. Retired: covered by `StepThreeTest`.
"""


def data(
    steps: str, always: str = "[1]", every_candidate: str = "[]", run_order: str = "[2, 1]"
) -> str:
    return (
        f"always = {always}\nevery_candidate = {every_candidate}\nrun_order = {run_order}\n"
        f'[[sections]]\nname = "Setup"\n[sections.steps]\n{steps}\n'
    )


def test_a_good_data_file_has_no_problems() -> None:
    assert problems(data('1 = "either"\n2 = "both"'), CHECKLIST) == []


def test_a_step_missing_from_the_checklist_is_a_problem() -> None:
    steps = '1 = "either"\n2 = "both"\n4 = { flavor = "either", web = ["x"] }'

    assert problems(data(steps), CHECKLIST) == ["step 4 is not in checklist.md"]


def test_a_retired_step_in_a_section_is_a_problem() -> None:
    steps = '1 = "either"\n2 = "both"\n3 = "either"'

    assert problems(data(steps), CHECKLIST) == ["retired step 3 is in Setup"]


def test_a_retired_step_on_the_always_list_is_a_problem() -> None:
    result = problems(data('1 = "either"\n2 = "both"', always="[1, 3]"), CHECKLIST)

    assert result == ["retired step 3 is on the Always list"]


def test_a_retired_step_on_the_every_candidate_list_is_a_problem() -> None:
    result = problems(data('1 = "either"\n2 = "both"', every_candidate="[1, 3]"), CHECKLIST)

    assert result == ["retired step 3 is on the every-candidate list"]


def test_an_every_candidate_step_in_no_section_is_a_problem() -> None:
    result = problems(data('1 = "either"', always="[]", every_candidate="[2]"), CHECKLIST)

    assert result == ["every-candidate step 2 is in no section", "live step 2 is in no section"]


def test_the_real_data_file_has_an_every_candidate_list_on_the_always_list() -> None:
    raw = tomllib.loads((DOCS / "checklist.toml").read_text())

    assert raw["every_candidate"] == [5, 6, 48, 62, 64]
    assert set(raw["every_candidate"]) <= set(raw["always"])


def test_an_always_step_in_no_section_is_a_problem() -> None:
    result = problems(data('2 = "both"', always="[1]"), CHECKLIST)

    assert result == ["Always step 1 is in no section", "live step 1 is in no section"]


def test_a_step_in_two_sections_is_a_problem() -> None:
    two = (
        data('1 = "either"\n2 = "both"')
        + '[[sections]]\nname = "Again"\n[sections.steps]\n1 = "either"\n'
    )

    assert problems(two, CHECKLIST) == ["step 1 is in Setup and Again"]


def test_a_flavor_that_differs_from_the_checklist_s_mark_is_a_problem() -> None:
    result = problems(data('1 = "either"\n2 = "google"'), CHECKLIST)

    assert result == ["step 2 is [google] here but [both] in checklist.md"]


def test_a_live_step_missing_from_the_run_order_is_a_problem() -> None:
    result = problems(data('1 = "either"\n2 = "both"', run_order="[1]"), CHECKLIST)

    assert result == ["live step 2 is not in the run order"]


def test_a_step_in_the_run_order_twice_is_a_problem() -> None:
    result = problems(data('1 = "either"\n2 = "both"', run_order="[2, 1, 2]"), CHECKLIST)

    assert result == ["step 2 is in the run order twice"]


def test_a_retired_or_unknown_step_in_the_run_order_is_a_problem() -> None:
    result = problems(data('1 = "either"\n2 = "both"', run_order="[2, 1, 3, 4]"), CHECKLIST)

    assert result == [
        "retired step 3 is in the run order",
        "run order step 4 is not in checklist.md",
    ]
