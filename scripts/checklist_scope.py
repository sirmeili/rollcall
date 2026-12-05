# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Print a release candidate's checklist scope for its record (docs/releasing.md, Checklist).

    uv run scripts/checklist_scope.py <previous release's tag> <candidate's tag>
    uv run scripts/checklist_scope.py <previous candidate's tag> <candidate's tag> --record <file>

Run it in the repository, with both tags fetched. It reads the checklist's triggers from
docs/checklist.toml and the steps' text from docs/checklist.md, as they are in the working tree,
and prints the full-run triggers that fire, the ones to check by hand, the files no section names,
the sections triggered and the record's step lines.

On rc.2 and later, give it the previous candidate's tag and the release's record, its body and
comments in a file. It prints the step lines to rerun in place of the record's step lines: the
every-candidate steps, the steps the changes since the previous candidate trigger, and each of the
record's steps without a pass. Then it prints the `Result:` lines of the passes that carry. On a
full run it reruns every step and carries nothing.
"""

import argparse
import sys
from pathlib import Path

from checklist import gitdiff
from checklist.carry import carry
from checklist.data import FLAVORS, Step, load, step_texts
from checklist.full_run import DataError
from checklist.scope import scope


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "previous",
        help="the previous final release's tag, such as v1.3.0, or with --record the previous"
        " candidate's",
    )
    parser.add_argument("candidate", help="the release candidate's tag, such as v1.4.0-rc.1")
    parser.add_argument(
        "--record",
        type=Path,
        help="the release's record, its body and comments, for a scope from the previous candidate",
    )
    args = parser.parse_args(argv)
    try:
        for tag in (args.previous, args.candidate):
            gitdiff.check_tag(tag)
        docs = Path(gitdiff.top_level()) / "docs"
        checklist = load(docs / "checklist.toml")
        texts = step_texts(docs / "checklist.md")
        result = scope(checklist, args.previous, args.candidate)
        if args.record:
            carried = carry(checklist, result, args.record.read_text())
            lines = _step_lines(carried.rerun, texts)
        else:
            lines = _step_lines(result.steps, texts)
    except (gitdiff.GitError, DataError, OSError) as error:
        print(f"checklist_scope: {error}", file=sys.stderr)
        return 1
    print(f"Scope of {args.candidate}, from {args.previous}.")
    _print("Full run", result.full_run, "no")
    _print("Check by hand, each a full run if it applies", result.by_hand, "nothing")
    _print("Unmapped files", result.unmapped, "none")
    sections = ["every section"] if result.is_full_run else result.sections
    _print("Sections", sections, "none")
    if args.record:
        _print("Rerun", lines, "none")
        results = [f"Result: {step.id} carried from {rc}" for step, rc in carried.carried]
        _print("Carried", results, "none")
    else:
        _print("Steps", lines, "none")
    return 0


def _step_lines(steps: list[Step], texts: dict) -> list[str]:
    lines = []
    for step in steps:
        if step.id not in texts:
            raise DataError(f"step {step.id} is in docs/checklist.toml but not docs/checklist.md")
        lines.append(f"- [ ] {step.id}: {texts[step.id].text} ({FLAVORS[step.flavor]})")
    return lines


def _print(heading: str, items: list[str], empty: str) -> None:
    print(f"\n{heading}:")
    if not items:
        print(empty)
    for item in items:
        print(item if item.startswith(("- ", "Result: ")) else f"- {item}")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
