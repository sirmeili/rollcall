"""The flavor of an alternating step (step 48, the Obtainium update), through the script's command
line: one flavor per release, the one it didn't run on in the previous release's record, read with
a fake `gh`; `google` when there's no record; both on a full run or a flavor's own change."""

import json
import os
import shutil
import sys
from pathlib import Path

import pytest
from conftest import CHECKLIST, DATA
from scope_repo import ScopeRepo, section

UPDATE = "- [ ] 7: Update from Obtainium."

ALTERNATE = """
[sections.steps.7]
flavor = "either"
alternate = true
both = { kotlin = ["google/", "foss/", "Flavor", "AppFlavor"] }
"""

FAKE_GH = """\
import json, os, sys
with open(os.environ["FAKE_GH_LOG"], "a") as log:
    log.write(json.dumps(sys.argv[1:]) + "\\n")
sys.stdout.write(open(os.environ["FAKE_GH_OUTPUT"]).read())
sys.exit(int(os.environ["FAKE_GH_EXIT"]))
"""


class FakeGh:
    """A `gh` on the script's PATH that prints the release records it's given."""

    def __init__(self, root: Path) -> None:
        self.root = root
        bin_dir = root / "bin"
        bin_dir.mkdir()
        gh = bin_dir / "gh"
        gh.write_text(f"#!{sys.executable}\n{FAKE_GH}")
        gh.chmod(0o755)
        self.env = {
            **os.environ,
            "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
            "FAKE_GH_LOG": str(root / "gh.log"),
            "FAKE_GH_OUTPUT": str(root / "gh.json"),
            "FAKE_GH_EXIT": "0",
        }
        self.records([])

    def records(self, records: list[dict], exit_code: int = 0) -> None:
        (self.root / "gh.json").write_text(json.dumps(records))
        self.env["FAKE_GH_EXIT"] = str(exit_code)

    def calls(self) -> list[list[str]]:
        log = self.root / "gh.log"
        return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []


def record(version: str, *results: str) -> dict:
    return {
        "title": f"RollCall release {version}",
        "body": "## Steps\n",
        "comments": [{"body": "\n".join(results)}],
    }


@pytest.fixture
def gh(tmp_path: Path) -> FakeGh:
    fake = tmp_path / "fake-gh"
    fake.mkdir()
    return FakeGh(fake)


@pytest.fixture
def alternating(repo: ScopeRepo) -> ScopeRepo:
    """The small checklist with step 7, an alternating step on the Always list."""
    repo.write("docs/checklist.md", CHECKLIST + "7. `[either]` Update from Obtainium.\n")
    data = DATA.replace("always = [1]", "always = [1, 7]")
    data = data.replace("run_order = [1, 2, 3, 4, 5]", "run_order = [1, 2, 3, 4, 5, 7]").replace(
        'kotlin = ["MainActivity",', 'kotlin = ["MainActivity", "Flavor",'
    )
    setup_end = data.index("\n[[sections]]", data.index('name = "Setup"'))
    repo.write("docs/checklist.toml", data[:setup_end] + ALTERNATE + data[setup_end:])
    return repo


def step_7(result) -> list[str]:
    assert result.returncode == 0, result.stderr
    return [line for line in section(result.stdout, "Steps") if line.startswith("- [ ] 7:")]


def test_it_runs_on_the_flavor_it_didn_t_run_on_in_the_previous_record(
    alternating: ScopeRepo, gh: FakeGh
) -> None:
    alternating.write("web/README.md", "# Web, changed\n")
    alternating.tag("v1.0.1-rc.1")
    gh.records(
        [
            record("1.0.1", "Result: 7 pass v1.0.1-rc.1 foss: wrong record"),
            record("1.0.0", "Result: 7 fail v1.0.0-rc.1 google: no", "Result: 1 pass x foss: y"),
        ]
    )

    result = alternating.scope("v1.0.0", "v1.0.1-rc.1", env=gh.env)

    assert step_7(result) == [f"{UPDATE} (foss)"]


def test_it_runs_on_google_when_gh_finds_no_record(alternating: ScopeRepo, gh: FakeGh) -> None:
    alternating.write("web/README.md", "# Web, changed\n")
    alternating.tag("v1.0.1-rc.1")
    gh.records([record("1.0.1", "Result: 7 pass v1.0.1-rc.1 google: another release")])

    result = alternating.scope("v1.0.0", "v1.0.1-rc.1", env=gh.env)

    assert step_7(result) == [f"{UPDATE} (google)"]
    assert "no record titled RollCall release 1.0.0, so step 7 runs on google" in result.stderr


def test_it_runs_on_google_when_it_ran_on_both_flavors_in_the_previous_record(
    alternating: ScopeRepo, gh: FakeGh
) -> None:
    alternating.write("web/README.md", "# Web, changed\n")
    alternating.tag("v1.0.1-rc.1")
    results = ("Result: 7 pass v1.0.0-rc.1 foss: one", "Result: 7 pass v1.0.0-rc.1 google: two")
    gh.records([record("1.0.0", *results)])

    result = alternating.scope("v1.0.0", "v1.0.1-rc.1", env=gh.env)

    assert step_7(result) == [f"{UPDATE} (google)"]
    assert result.stderr == ""


def test_it_runs_on_google_when_gh_fails(alternating: ScopeRepo, gh: FakeGh) -> None:
    alternating.write("web/README.md", "# Web, changed\n")
    alternating.tag("v1.0.1-rc.1")
    gh.records([record("1.0.0", "Result: 7 pass v1.0.0-rc.1 google: unread")], exit_code=1)

    failed = alternating.scope("v1.0.0", "v1.0.1-rc.1", env=gh.env)
    git_only = gh.root / "git-only"
    git_only.mkdir()
    (git_only / "git").symlink_to(shutil.which("git") or "git")
    missing = alternating.scope("v1.0.0", "v1.0.1-rc.1", env={**gh.env, "PATH": str(git_only)})

    for result in (failed, missing):
        assert step_7(result) == [f"{UPDATE} (google)"]
        assert "so step 7 runs on google" in result.stderr


def test_it_runs_on_both_flavors_on_a_full_run(alternating: ScopeRepo, gh: FakeGh) -> None:
    alternating.write("deploy/new.yaml", "x: 1\n")
    alternating.tag("v1.0.1-rc.1")
    gh.records([record("1.0.0", "Result: 7 pass v1.0.0-rc.1 google: updated")])

    result = alternating.scope("v1.0.0", "v1.0.1-rc.1", env=gh.env)

    assert section(result.stdout, "Full run") == ["- unmapped files"]
    assert step_7(result) == [f"{UPDATE} (google, foss)"]
    assert gh.calls() == []


@pytest.mark.parametrize(
    "path",
    [
        "android/app/src/google/java/io/example/TagReader.kt",
        "android/app/src/foss/java/io/example/TagReader.kt",
        "android/app/src/main/java/io/example/Flavor.kt",
    ],
)
def test_it_runs_on_both_flavors_when_a_flavor_s_own_code_changes(
    alternating: ScopeRepo, gh: FakeGh, path: str
) -> None:
    alternating.write(path, "class X\n")
    alternating.tag("v1.0.1-rc.1")

    result = alternating.scope("v1.0.0", "v1.0.1-rc.1", env=gh.env)

    assert section(result.stdout, "Full run") == ["no"]
    assert step_7(result) == [f"{UPDATE} (google, foss)"]
    assert gh.calls() == []


def test_from_an_earlier_candidate_it_keeps_the_flavor_it_ran_on_in_this_release(
    alternating: ScopeRepo, gh: FakeGh
) -> None:
    alternating.write("web/README.md", "# Web, changed\n")
    alternating.tag("v1.0.1-rc.1")
    alternating.write("web/README.md", "# Web, changed again\n")
    alternating.tag("v1.0.1-rc.2")
    gh.records(
        [
            record("1.0.0", "Result: 7 pass v1.0.0-rc.1 google: the previous release"),
            record("1.0.1", "Result: 7 pass v1.0.1-rc.1 foss: this release"),
        ]
    )

    result = alternating.scope("v1.0.1-rc.1", "v1.0.1-rc.2", env=gh.env)

    assert step_7(result) == [f"{UPDATE} (foss)"]


def test_a_change_in_the_main_source_set_is_not_a_flavor_s_own(
    alternating: ScopeRepo, gh: FakeGh
) -> None:
    alternating.write("android/app/src/main/java/io/example/TagReader.kt", "class X\n")
    alternating.tag("v1.0.1-rc.1")
    gh.records([record("1.0.0", "Result: 7 pass v1.0.0-rc.1 foss: updated")])

    result = alternating.scope("v1.0.0", "v1.0.1-rc.1", env=gh.env)

    assert step_7(result) == [f"{UPDATE} (google)"]


def test_on_an_every_candidate_list_it_reruns_on_the_flavor_it_ran_on_in_this_release(
    alternating: ScopeRepo, gh: FakeGh
) -> None:
    data = alternating.root / "docs/checklist.toml"
    data.write_text("every_candidate = [7]\n" + data.read_text())
    alternating.write("web/README.md", "# Web, changed\n")
    alternating.tag("v1.0.1-rc.1")
    alternating.write("web/README.md", "# Web, changed again\n")
    alternating.tag("v1.0.1-rc.2")
    gh.records([record("1.0.1", "Result: 7 pass v1.0.1-rc.1 foss: this release")])
    path = alternating.root / "record.md"
    path.write_text("## Steps\n\n- [x] 7: Update from Obtainium. (foss)\n")

    result = alternating.scope("v1.0.1-rc.1", "v1.0.1-rc.2", "--record", str(path), env=gh.env)

    assert result.returncode == 0, result.stderr
    assert section(result.stdout, "Rerun") == [f"{UPDATE} (foss)"]


def test_from_an_earlier_candidate_it_reruns_on_both_flavors_when_it_ran_on_both_in_this_release(
    alternating: ScopeRepo, gh: FakeGh
) -> None:
    data = alternating.root / "docs/checklist.toml"
    data.write_text("every_candidate = [7]\n" + data.read_text())
    alternating.write("web/README.md", "# Web, changed\n")
    alternating.tag("v1.0.1-rc.1")
    alternating.write("web/README.md", "# Web, changed again\n")
    alternating.tag("v1.0.1-rc.2")
    results = ("Result: 7 pass v1.0.1-rc.1 google: one", "Result: 7 pass v1.0.1-rc.1 foss: two")
    gh.records([record("1.0.1", *results)])
    path = alternating.root / "record.md"
    path.write_text("## Steps\n\n- [x] 7: Update from Obtainium. (google, foss)\n")

    result = alternating.scope("v1.0.1-rc.1", "v1.0.1-rc.2", "--record", str(path), env=gh.env)

    assert result.returncode == 0, result.stderr
    assert section(result.stdout, "Rerun") == [f"{UPDATE} (google, foss)"]
