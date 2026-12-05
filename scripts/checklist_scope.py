# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Print a release candidate's checklist scope for its record (docs/releasing.md, Checklist).

    uv run scripts/checklist_scope.py <previous release's tag> <candidate's tag>
    uv run scripts/checklist_scope.py --check <base> <head>

Run it in the repository, with both tags or commits fetched. It reads the checklist's triggers from
docs/checklist.toml and the steps' text from docs/checklist.md, as they are in the working tree,
and prints the full-run triggers that fire, the ones to check by hand, the files no section names,
the sections triggered and the record's step lines.

With --check, run on each pull request, it fails if the changes from <base> to <head> hold a file
no section names and that isn't in trigger_nothing, and lists them, so the pull request that adds
a file maps it.
"""

import argparse
import sys
from pathlib import Path

from checklist import gitdiff
from checklist.data import FLAVORS, load, step_texts
from checklist.full_run import DataError
from checklist.scope import Scope, scope, unmapped

CHECK_FAILED = """
Name each in a section of docs/checklist.toml, or in its trigger_nothing list if no checklist
step covers it (docs/checklist.md). Unmapped, it makes a release candidate a full run."""


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--check",
        action="store_true",
        help="fail on a changed file no section names, given a pull request's base and head",
    )
    parser.add_argument("previous", help="the previous final release's tag, such as v1.3.0")
    parser.add_argument("candidate", help="the release candidate's tag, such as v1.4.0-rc.1")
    args = parser.parse_args(argv)
    if args.check:
        return _check(args.previous, args.candidate)
    try:
        for tag in (args.previous, args.candidate):
            gitdiff.check_tag(tag)
        docs = Path(gitdiff.top_level()) / "docs"
        checklist = load(docs / "checklist.toml")
        texts = step_texts(docs / "checklist.md")
        result = scope(checklist, args.previous, args.candidate)
        lines = _step_lines(result, texts)
    except (gitdiff.GitError, DataError) as error:
        print(f"checklist_scope: {error}", file=sys.stderr)
        return 1
    for note in result.notes:
        print(f"checklist_scope: {note}", file=sys.stderr)
    print(f"Scope of {args.candidate}, from {args.previous}.")
    _print("Full run", result.full_run, "no")
    _print("Check by hand, each a full run if it applies", result.by_hand, "nothing")
    _print("Unmapped files", result.unmapped, "none")
    sections = ["every section"] if result.is_full_run else result.sections
    _print("Sections", sections, "none")
    _print("Steps", lines, "none")
    return 0


def _check(base: str, head: str) -> int:
    try:
        for rev in (base, head):
            gitdiff.check_tag(rev)
        checklist = load(Path(gitdiff.top_level()) / "docs" / "checklist.toml")
        files = unmapped(checklist, base, head)
    except gitdiff.GitError as error:
        print(f"checklist_scope: {error}", file=sys.stderr)
        return 1
    if not files:
        print("Every changed file is mapped in docs/checklist.toml.")
        return 0
    _print("Unmapped files", files, "none")
    print(CHECK_FAILED)
    return 1


def _step_lines(result: Scope, texts: dict) -> list[str]:
    lines = []
    for step in result.steps:
        if step.id not in texts:
            raise DataError(f"step {step.id} is in docs/checklist.toml but not docs/checklist.md")
        lines.append(f"- [ ] {step.id}: {texts[step.id].text} ({FLAVORS[step.flavor]})")
    return lines


def _print(heading: str, items: list[str], empty: str) -> None:
    print(f"\n{heading}:")
    if not items:
        print(empty)
    for item in items:
        print(item if item.startswith("- ") else f"- {item}")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
