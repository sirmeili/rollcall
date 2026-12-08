"""Carried results (GLOSSARY.md): on rc.2 and later, which steps rerun and which keep their pass
from an earlier release candidate, read from the release's record."""

import re
from dataclasses import dataclass

from checklist.data import Checklist, Step
from checklist.scope import Scope, in_run_order

# A step line in the record's Steps, ticked or not.
STEP_LINE = re.compile(r"^\s*- \[[ xX]\] (\d+):", re.MULTILINE)
# `Result: <id> <pass|fail|waived> <candidate tag> <flavor>: …`, or `Result: <id> carried from
# rc.N`.
RESULT = re.compile(
    r"^\s*Result: (\d+) (?:(\w+) \S*?(rc\.\d+) (\w+):|carried from (rc\.\d+))", re.MULTILINE
)
CARRIED = "carried"
ANY = "any"


@dataclass
class Carry:
    rerun: list[Step]
    # Each carried step, and the release candidate its pass is from, such as `rc.1`.
    carried: list[tuple[Step, str]]


def carry(checklist: Checklist, result: Scope, record: str) -> Carry:
    """Rerun the every-candidate steps, the steps the changes trigger and each step in the record
    without a pass, in run order; carry the record's other steps. On a full run, rerun them all."""
    # The scope's steps carry the flavor an alternating step runs on in this candidate.
    steps = {step.id: step for step in [*checklist.steps(), *result.steps]}
    if result.is_full_run:
        return Carry(result.steps, [])
    rerun = {step.id for step in result.triggered}
    rerun |= {step for step in checklist.every_candidate if step in steps}
    results = _latest_results(record, steps)
    carried = []
    for step in sorted({int(m) for m in STEP_LINE.findall(record)} & steps.keys() - rerun):
        source = _passed(steps[step], results.get(step, {}))
        if source:
            carried.append((steps[step], source))
        else:
            rerun.add(step)
    return Carry(in_run_order([steps[s] for s in rerun], checklist.run_order), carried)


def _latest_results(record: str, steps: dict[int, Step]) -> dict[int, dict[str, tuple[str, str]]]:
    """Each step's latest result, as (pass, fail, waived or carried, candidate): on each flavor for
    a `[both]` step, else on any. A carried result stands for every flavor."""
    results: dict[int, dict[str, tuple[str, str]]] = {}
    for match in RESULT.finditer(record):
        step, status, rc, flavor, carried_from = match.groups()
        both = int(step) in steps and steps[int(step)].flavor == "both"
        if carried_from:
            results[int(step)] = {CARRIED: (CARRIED, carried_from)}
        else:
            results.setdefault(int(step), {})[flavor if both else ANY] = (status, rc)
    return results


def _passed(step: Step, flavors: dict[str, tuple[str, str]]) -> str | None:
    """The latest release candidate among the step's passes, or None without a pass on every
    flavor it needs."""
    if not flavors or any(status not in ("pass", CARRIED) for status, _ in flavors.values()):
        return None
    needs = {"google", "foss"} if step.flavor == "both" else {ANY}
    if CARRIED not in flavors and not needs <= flavors.keys():
        return None
    return max((rc for _, rc in flavors.values()), key=lambda rc: int(rc.removeprefix("rc.")))
