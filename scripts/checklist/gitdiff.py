"""What changed between two tags, read with git in the current directory's repository."""

import re
import subprocess
from dataclasses import dataclass, field

HUNK = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")


class GitError(Exception):
    pass


def git(*args: str) -> str:
    result = subprocess.run(["git", *args], capture_output=True, text=True)
    if result.returncode != 0:
        raise GitError(result.stderr.strip() or f"git {' '.join(args)} failed")
    return result.stdout


def top_level() -> str:
    return git("rev-parse", "--show-toplevel").strip()


def check_tag(tag: str) -> None:
    try:
        git("rev-parse", "--verify", "--quiet", f"{tag}^{{commit}}")
    except GitError:
        raise GitError(f"no tag or commit named {tag}") from None


def merge_base(base: str, head: str) -> str:
    return git("merge-base", base, head).strip()


def _from_top(path: str) -> str:
    """The path from the repository's root, whichever folder the script runs in, as CI's check
    runs in scripts/. Git reads a plain one from the current directory."""
    return f":(top){path}"


def changed_files(previous: str, candidate: str, paths: list[str]) -> list[str]:
    """The files changed between the two tags under `paths`, a renamed one under both names."""
    out = git(
        "diff", "--name-only", "--no-renames", previous, candidate, "--", *map(_from_top, paths)
    )
    return sorted(line for line in out.splitlines() if line)


@dataclass
class FileDiff:
    """A file's changed lines, as (line number, text), on the previous tag's side and the other."""

    removed: list[tuple[int, str]] = field(default_factory=list)
    added: list[tuple[int, str]] = field(default_factory=list)


def file_diff(previous: str, candidate: str, path: str) -> FileDiff:
    out = git(
        "diff", "-U0", "--no-renames", "--no-color", previous, candidate, "--", _from_top(path)
    )
    diff = FileDiff()
    old = new = 0
    in_hunk = False  # Before the first hunk come the file's headers, such as `--- a/path`.
    for line in out.splitlines():
        hunk = HUNK.match(line)
        if hunk:
            old, new, in_hunk = int(hunk[1]), int(hunk[3]), True
        elif in_hunk and line.startswith("-"):
            diff.removed.append((old, line[1:]))
            old += 1
        elif in_hunk and line.startswith("+"):
            diff.added.append((new, line[1:]))
            new += 1
    return diff


def show(rev: str, path: str) -> str:
    """The file at that tag, or nothing if it isn't there."""
    try:
        return git("show", f"{rev}:{path}")
    except GitError:
        return ""
