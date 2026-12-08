"""A release's record, read with gh: the flavors a step ran on there (docs/releasing.md, The
release record)."""

import json
import re
import subprocess

from checklist.full_run import VERSION


class NoRecord(Exception):
    pass


def title(tag: str) -> str:
    """The title of the record of the release a tag belongs to."""
    match = VERSION.search(tag)
    return f"RollCall release {'.'.join(match.group(1, 2, 3)) if match else tag}"


def is_candidate(tag: str) -> bool:
    match = VERSION.search(tag)
    return bool(match and "-rc." in match[0])


def flavors_ran(step_id: int, tag: str) -> set[str]:
    """The flavors with a pass or a fail for the step on the record of the tag's release."""
    command = ["gh", "issue", "list", "--state", "all", "--label", "release-check"]
    command += ["--search", f'"{title(tag)}" in:title', "--json", "title,body,comments"]
    try:
        out = subprocess.run(command, capture_output=True, text=True)
    except OSError as error:
        raise NoRecord(f"gh can't run ({error})") from None
    if out.returncode != 0:
        raise NoRecord(f"gh can't read the records ({out.stderr.strip() or out.returncode})")
    records = [issue for issue in json.loads(out.stdout) if issue["title"] == title(tag)]
    if not records:
        raise NoRecord(f"no record titled {title(tag)}")
    result = re.compile(rf"^Result: {step_id} (?:pass|fail) \S+ (google|foss)\b", re.MULTILINE)
    texts = [records[0]["body"], *(comment["body"] for comment in records[0]["comments"])]
    return {flavor for text in texts for flavor in result.findall(text)}
