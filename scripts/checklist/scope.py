"""A release candidate's scope: which sections its changes trigger, the files no section names, the
full-run triggers that fire, and the steps in scope."""

from dataclasses import dataclass, field, replace
from typing import NamedTuple

from checklist import deps, full_run, gitdiff, record
from checklist.data import Checklist, DataError, Section, Step
from checklist.triggers import Triggers


@dataclass
class Scope:
    full_run: list[str]
    by_hand: list[str]
    unmapped: list[str]
    sections: list[str]
    steps: list[Step]
    # The steps the changes trigger, leaving out the Always steps they don't: on a full run, all.
    triggered: list[Step]
    # What the tester should know about how the scope was worked out, such as a record not found.
    notes: list[str] = field(default_factory=list)

    @property
    def is_full_run(self) -> bool:
        return bool(self.full_run)


class Mapped(NamedTuple):
    """What the changed files fire: the sections, the steps with triggers of their own, and the
    files, or their lines, that no table of triggers covers."""

    sections: set[str]
    steps: set[int]
    unmapped: list[str]


def scope(checklist: Checklist, previous: str, candidate: str) -> Scope:
    changed = gitdiff.changed_files(previous, candidate, checklist.changes)
    fired, fired_own, unmapped = _map(checklist, previous, candidate, changed)
    triggers = full_run.check(checklist.full_run, previous, candidate, changed)
    reasons = triggers.full_run + (["unmapped files"] if unmapped else [])
    steps = triggered = checklist.steps()
    if not reasons:
        steps = [s for s in steps if _in_scope(s, checklist, fired, fired_own)]
        triggered = [s for s in steps if _triggered(s, checklist, fired, fired_own)]
    notes: list[str] = []
    flavored = {
        s.id: _alternate(s, previous, changed, bool(reasons), notes) for s in steps if s.alternate
    }
    steps = [flavored.get(s.id, s) for s in steps]
    triggered = [flavored.get(s.id, s) for s in triggered]
    return Scope(
        full_run=reasons,
        by_hand=triggers.by_hand,
        unmapped=unmapped,
        sections=[s.name for s in checklist.sections if s.name in fired],
        steps=in_run_order(steps, checklist.run_order),
        triggered=in_run_order(triggered, checklist.run_order),
        notes=notes,
    )


def unmapped(checklist: Checklist, base: str, head: str) -> list[str]:
    """The files changed since `base`'s common ancestor with `head` that no section names and that
    don't trigger nothing, a pull request's diff."""
    base = gitdiff.merge_base(base, head)
    changed = gitdiff.changed_files(base, head, checklist.changes)
    return _map(checklist, base, head, changed).unmapped


def _map(checklist: Checklist, previous: str, candidate: str, changed: list[str]) -> Mapped:
    """Map each changed file to the tables of triggers that cover it."""
    sections = {s.name: _section_triggers(s, checklist) for s in checklist.sections}
    own = {step.id: Triggers(step.only) for step in checklist.steps() if step.only is not None}
    nothing = Triggers(checklist.trigger_nothing)
    every = [*sections.values(), *own.values(), nothing]

    fired: set[str] = set()
    fired_own: set[int] = set()
    unmapped = []
    for path in changed:
        if _dev_only(path, previous, candidate):
            continue
        if any(path in t.parts for t in every):
            hits, missed = _changed_parts(path, previous, candidate, every)
        else:
            hits = {i for i, t in enumerate(every) if t.names(path)}
            missed = [] if hits else [path]
        fired.update(name for i, name in enumerate(sections) if i in hits)
        fired_own.update(step for i, step in enumerate(own, len(sections)) if i in hits)
        unmapped += missed
    return Mapped(fired, fired_own, unmapped)


def in_run_order(steps: list[Step], run_order: list[int]) -> list[Step]:
    for step in steps:
        if step.id not in run_order:
            raise DataError(f"step {step.id} is not in the run order in docs/checklist.toml")
    return sorted(steps, key=lambda s: run_order.index(s.id))


def _alternate(step: Step, previous: str, changed: list[str], full: bool, notes: list[str]) -> Step:
    """An alternating step on both flavors, on a full run or when a trigger in its `both` fires,
    or else on the one it didn't run on in the previous release's record. From an earlier release
    candidate, the record is this release's, and the step keeps the flavor, or both flavors, it
    ran on there."""
    both = Triggers(step.both or {})
    if full or any(both.names(path) for path in changed):
        return replace(step, flavor="both")
    try:
        ran = record.flavors_ran(step.id, previous)
    except record.NoRecord as error:
        notes.append(f"{error}, so step {step.id} runs on google")
        return replace(step, flavor="google")
    candidate = record.is_candidate(previous)
    if candidate and len(ran) == 2:
        return replace(step, flavor="both")
    if len(ran) != 1:
        return replace(step, flavor="google")
    flavor = ran.pop()
    if not candidate:
        flavor = "foss" if flavor == "google" else "google"
    return replace(step, flavor=flavor)


def _section_triggers(section: Section, checklist: Checklist) -> Triggers:
    tables = [section.triggers]
    if section.triggers.get("shared_web"):
        tables.append(checklist.shared_web)
    return Triggers(*tables)


def _dev_only(path: str, previous: str, candidate: str) -> bool:
    """Whether the file's change touches only dev dependencies, so it triggers no section. Only a
    dependency file is read, since another may not be text."""
    return deps.watches(path) and deps.dev_only(
        path, gitdiff.show(previous, path), gitdiff.show(candidate, path)
    )


def _in_scope(step: Step, checklist: Checklist, fired: set[str], fired_own: set[int]) -> bool:
    return step.id in checklist.always or _triggered(step, checklist, fired, fired_own)


def _triggered(step: Step, checklist: Checklist, fired: set[str], fired_own: set[int]) -> bool:
    if step.only is not None:
        return step.id in fired_own
    return any(step in s.steps for s in checklist.sections if s.name in fired)


def _changed_parts(
    path: str, previous: str, candidate: str, every: list[Triggers]
) -> tuple[set[int], list[str]]:
    """The triggers a file's changed lines fire, and the file with its lines that none covers."""
    diff = gitdiff.file_diff(previous, candidate, path)
    old, new = gitdiff.show(previous, path), gitdiff.show(candidate, path)
    covered_old = [t.part_lines(path, old) for t in every]
    covered_new = [t.part_lines(path, new) for t in every]
    hits: set[int] = set()
    missed: dict[str, list[int]] = {"line": [], "removed line": []}
    for kind, side, covered in (
        ("line", diff.added, covered_new),
        ("removed line", diff.removed, covered_old),
    ):
        for number, _ in side:
            found = {i for i, lines in enumerate(covered) if number in lines}
            hits |= found
            if not found:
                missed[kind].append(number)
    where = [_lines(kind, numbers) for kind, numbers in missed.items() if numbers]
    return hits, [f"{path} ({', '.join(where)})"] if where else []


def _lines(kind: str, numbers: list[int]) -> str:
    """Line numbers as ranges: `line 4`, `lines 1-4, 10-11`."""
    ranges: list[list[int]] = []
    for number in numbers:
        if ranges and number == ranges[-1][-1] + 1:
            ranges[-1].append(number)
        else:
            ranges.append([number])
    text = ", ".join(f"{r[0]}-{r[-1]}" if len(r) > 1 else str(r[0]) for r in ranges)
    return f"{kind}s {text}" if len(numbers) > 1 else f"{kind} {text}"
