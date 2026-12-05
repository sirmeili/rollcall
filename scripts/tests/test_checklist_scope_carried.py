"""Carried results, through the scope script's command line: on rc.2 and later, given the previous
candidate's tag, the candidate's and the release's record, the steps to rerun and the results that
carry."""

import subprocess

import pytest
from conftest import DATA
from scope_repo import ScopeRepo, section

PAIR = "- [ ] 1: Pair the phone with a code. (either)"
SCAN = "- [ ] 2: Tap a spool: the card shows it. (either)"
SWAP = "- [ ] 3: Install the other flavor over the top. (google, foss)"
SIGN_IN = "- [ ] 4: Sign in: Inventory shows the stock. (browser)"
STORAGE = "- [ ] 5: Encrypted storage: only hex values. (either)"

# The release's record after rc.1: its steps in scope, and a pass for each.
STEPS = """\
## Steps

- [x] 1: Pair the phone with a code. (either)
- [x] 2: Tap a spool: the card shows it. (either)
- [ ] 4: Sign in: Inventory shows the stock. (browser)
"""
PASSES = """\
Result: 1 pass v1.0.1-rc.1 google: paired
Result: 2 pass v1.0.1-rc.1 foss: showed the spool
Result: 4 pass v1.0.1-rc.1 browser: showed the stock
"""


@pytest.fixture
def rc1(repo: ScopeRepo) -> ScopeRepo:
    """The repository with `v1.0.1-rc.1` tagged, and step 4 on the every-candidate list."""
    repo.write("docs/checklist.toml", "every_candidate = [4]\n" + DATA)
    repo.tag("v1.0.1-rc.1")
    return repo


def carry(
    repo: ScopeRepo, candidate: str, record: str, previous: str = "v1.0.1-rc.1"
) -> subprocess.CompletedProcess[str]:
    path = repo.root / "record.md"
    path.write_text(record)
    result = repo.scope(previous, candidate, "--record", str(path))
    assert result.returncode == 0, result.stderr
    return result


def test_with_nothing_triggered_only_the_every_candidate_steps_rerun(rc1: ScopeRepo) -> None:
    rc1.write("web/README.md", "# Web, changed\n")
    rc1.tag("v1.0.1-rc.2")

    result = carry(rc1, "v1.0.1-rc.2", STEPS + PASSES)

    assert result.stdout.startswith("Scope of v1.0.1-rc.2, from v1.0.1-rc.1.\n")
    assert section(result.stdout, "Rerun") == [SIGN_IN]
    assert section(result.stdout, "Carried") == [
        "Result: 1 carried from rc.1",
        "Result: 2 carried from rc.1",
    ]


def test_a_step_the_changes_since_the_previous_candidate_trigger_reruns(rc1: ScopeRepo) -> None:
    rc1.write("web/src/lib/phone/scan-flow.ts", "export {};\n")
    rc1.tag("v1.0.1-rc.2")

    result = carry(rc1, "v1.0.1-rc.2", STEPS + PASSES)

    assert section(result.stdout, "Sections") == ["- Scanning"]
    assert section(result.stdout, "Rerun") == [SCAN, SIGN_IN]
    assert section(result.stdout, "Carried") == ["Result: 1 carried from rc.1"]


def test_the_steps_to_rerun_are_listed_in_run_order(rc1: ScopeRepo) -> None:
    data = "every_candidate = [4]\n" + DATA.replace("[1, 2, 3, 4, 5]", "[5, 4, 3, 2, 1]")
    rc1.write("docs/checklist.toml", data)
    rc1.write("web/src/lib/phone/scan-flow.ts", "export {};\n")
    rc1.tag("v1.0.1-rc.2")

    result = carry(rc1, "v1.0.1-rc.2", STEPS + PASSES)

    assert section(result.stdout, "Rerun") == [SIGN_IN, SCAN]


def test_a_failed_step_reruns(rc1: ScopeRepo) -> None:
    rc1.tag("v1.0.1-rc.2")
    failed = PASSES.replace("2 pass", "2 fail")

    result = carry(rc1, "v1.0.1-rc.2", STEPS + failed)

    assert section(result.stdout, "Rerun") == [SCAN, SIGN_IN]
    assert section(result.stdout, "Carried") == ["Result: 1 carried from rc.1"]


def test_a_waived_step_reruns(rc1: ScopeRepo) -> None:
    rc1.tag("v1.0.1-rc.2")
    waived = PASSES.replace("2 pass", "2 waived")

    result = carry(rc1, "v1.0.1-rc.2", STEPS + waived)

    assert section(result.stdout, "Rerun") == [SCAN, SIGN_IN]


def test_a_step_with_no_result_yet_reruns(rc1: ScopeRepo) -> None:
    rc1.tag("v1.0.1-rc.2")
    no_scan = PASSES.replace("Result: 2 pass v1.0.1-rc.1 foss: showed the spool\n", "")

    result = carry(rc1, "v1.0.1-rc.2", STEPS + no_scan)

    assert section(result.stdout, "Rerun") == [SCAN, SIGN_IN]
    assert section(result.stdout, "Carried") == ["Result: 1 carried from rc.1"]


def test_a_step_that_failed_and_then_passed_carries_the_later_pass(rc1: ScopeRepo) -> None:
    rc1.tag("v1.0.1-rc.2")
    rc1.tag("v1.0.1-rc.3")
    record = (
        STEPS
        + PASSES.replace("2 pass", "2 fail")
        + "Result: 1 carried from rc.1\n"
        + "Result: 2 pass v1.0.1-rc.2 google: showed the spool\n"
        + "Result: 4 pass v1.0.1-rc.2 browser: showed the stock\n"
    )

    result = carry(rc1, "v1.0.1-rc.3", record, previous="v1.0.1-rc.2")

    assert section(result.stdout, "Carried") == [
        "Result: 1 carried from rc.1",
        "Result: 2 carried from rc.2",
    ]


def test_a_step_that_passed_and_then_failed_reruns(rc1: ScopeRepo) -> None:
    rc1.tag("v1.0.1-rc.2")
    rc1.tag("v1.0.1-rc.3")
    record = STEPS + PASSES + "Result: 2 fail v1.0.1-rc.2 google: no beep\n"

    result = carry(rc1, "v1.0.1-rc.3", record, previous="v1.0.1-rc.2")

    assert section(result.stdout, "Rerun") == [SCAN, SIGN_IN]


def test_a_both_flavors_step_carries_only_with_a_pass_on_each(rc1: ScopeRepo) -> None:
    rc1.tag("v1.0.1-rc.2")
    one = "Result: 3 pass v1.0.1-rc.1 google: still set up\n"
    other = "Result: 3 pass v1.0.1-rc.1 foss: still set up\n"
    steps = STEPS + SWAP.replace("- [ ]", "- [x]") + "\n"

    half = carry(rc1, "v1.0.1-rc.2", steps + PASSES + one)
    both = carry(rc1, "v1.0.1-rc.2", steps + PASSES + one + other)

    assert section(half.stdout, "Rerun") == [SWAP, SIGN_IN]
    assert section(both.stdout, "Carried") == [
        "Result: 1 carried from rc.1",
        "Result: 2 carried from rc.1",
        "Result: 3 carried from rc.1",
    ]


def test_on_a_full_run_every_step_reruns_and_nothing_carries(rc1: ScopeRepo) -> None:
    rc1.write("android/app/src/main/AndroidManifest.xml", "<manifest>\n</manifest>\n")
    rc1.tag("v1.0.1-rc.2")

    result = carry(rc1, "v1.0.1-rc.2", STEPS + PASSES)

    assert section(result.stdout, "Full run") != ["no"]
    assert section(result.stdout, "Rerun") == [PAIR, SCAN, SWAP, SIGN_IN, STORAGE]
    assert section(result.stdout, "Carried") == ["none"]


def test_a_record_that_can_t_be_read_is_an_error(rc1: ScopeRepo) -> None:
    rc1.tag("v1.0.1-rc.2")

    result = rc1.scope("v1.0.1-rc.1", "v1.0.1-rc.2", "--record", "missing.md")

    assert result.returncode == 1
    assert result.stderr.startswith("checklist_scope: ")
    assert "missing.md" in result.stderr
