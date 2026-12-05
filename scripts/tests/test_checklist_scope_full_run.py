"""The scope script's full-run triggers, one of each kind, and its errors."""

from conftest import DOCKERFILE, MANIFEST
from scope_repo import ScopeRepo, section

EVERY_STEP = ["1", "2", "3", "4", "5"]


def step_ids(output: str) -> list[str]:
    return [line.split(":")[0].removeprefix("- [ ] ") for line in section(output, "Steps")]


def test_a_minor_version_is_a_full_run(repo: ScopeRepo) -> None:
    repo.tag("v1.1.0-rc.1")

    result = repo.scope("v1.0.0", "v1.1.0-rc.1")

    assert section(result.stdout, "Full run") == ["- a major or minor version: 1.0.0 to 1.1.0"]
    assert step_ids(result.stdout) == EVERY_STEP


def test_a_major_version_is_a_full_run_from_an_app_tag(repo: ScopeRepo) -> None:
    repo.git("tag", "app-v1.3.0", "v1.0.0")
    repo.tag("v2.0.0-rc.1")

    result = repo.scope("app-v1.3.0", "v2.0.0-rc.1")

    assert section(result.stdout, "Full run") == ["- a major or minor version: 1.3.0 to 2.0.0"]


def test_a_patch_version_is_not_a_full_run(repo: ScopeRepo) -> None:
    repo.tag("v1.0.1-rc.1")
    repo.tag("v1.0.1-rc.2")

    result = repo.scope("v1.0.1-rc.1", "v1.0.1-rc.2")

    assert section(result.stdout, "Full run") == ["no"]


def test_a_changed_line_that_matches_is_a_full_run(repo: ScopeRepo) -> None:
    repo.write(
        "android/app/src/main/AndroidManifest.xml",
        MANIFEST.replace("INTERNET", 'INTERNET" />\n    <uses-permission android:name="x.NFC'),
    )
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Full run") == [
        "- a change to the permissions in an AndroidManifest.xml: "
        "android/app/src/main/AndroidManifest.xml"
    ]
    assert step_ids(result.stdout) == EVERY_STEP


def test_a_change_only_to_the_ignored_part_of_a_line_is_not_a_full_run(repo: ScopeRepo) -> None:
    repo.write("Dockerfile", DOCKERFILE.replace("sha256:1111", "sha256:2222"))
    repo.tag("v1.0.1-rc.1")
    repo.write("Dockerfile", DOCKERFILE.replace("3.12-slim@sha256:1111", "3.13-slim@sha256:3333"))
    repo.tag("v1.0.1-rc.2")

    digest = repo.scope("v1.0.0", "v1.0.1-rc.1")
    python = repo.scope("v1.0.1-rc.1", "v1.0.1-rc.2")

    assert section(digest.stdout, "Full run") == ["- unmapped files"]
    assert section(python.stdout, "Full run") == [
        "- a change to the image's base, other than a digest update: Dockerfile",
        "- unmapped files",
    ]


def test_a_changed_line_that_does_not_match_is_not_a_full_run(repo: ScopeRepo) -> None:
    repo.write("Dockerfile", DOCKERFILE.replace("node:24", "node:26"))
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Full run") == ["- unmapped files"]


def test_manual_triggers_are_listed_to_check_by_hand(repo: ScopeRepo) -> None:
    repo.tag("v1.0.1-rc.1")
    repo.write("server/src/rollcall/migrations/versions/0042_move.py", "def upgrade(): pass\n")
    repo.tag("v1.0.1-rc.2")

    quiet = repo.scope("v1.0.0", "v1.0.1-rc.1")
    migration = repo.scope("v1.0.1-rc.1", "v1.0.1-rc.2")

    heading = "Check by hand, each a full run if it applies"
    assert section(quiet.stdout, heading) == ["- a changed release key"]
    assert section(migration.stdout, heading) == [
        "- a changed release key",
        "- a migration that restoring a backup can't undo: "
        "server/src/rollcall/migrations/versions/0042_move.py",
    ]


def test_an_unknown_tag_is_an_error(repo: ScopeRepo) -> None:
    result = repo.scope("v1.0.0", "v9.9.9-rc.1")

    assert result.returncode == 1
    assert "no tag or commit named v9.9.9-rc.1" in result.stderr


def test_a_tag_without_a_version_is_an_error(repo: ScopeRepo) -> None:
    repo.tag("latest")

    result = repo.scope("v1.0.0", "latest")

    assert result.returncode == 1
    assert "latest names no version" in result.stderr


def test_an_unknown_kind_of_full_run_trigger_is_an_error(repo: ScopeRepo) -> None:
    data = (repo.root / "docs/checklist.toml").read_text()
    repo.write("docs/checklist.toml", data.replace('kind = "version"', 'kind = "guess"'))
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 1
    assert "unknown kind, 'guess'" in result.stderr


def test_a_step_missing_from_the_checklist_is_an_error(repo: ScopeRepo) -> None:
    text = (repo.root / "docs/checklist.md").read_text()
    repo.write("docs/checklist.md", text.replace("1. `[either]` Pair", "Pair"))
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 1
    assert "step 1 is in docs/checklist.toml but not docs/checklist.md" in result.stderr


def test_a_data_file_that_isn_t_toml_is_an_error_without_a_traceback(repo: ScopeRepo) -> None:
    repo.write("docs/checklist.toml", "always = [1\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 1
    assert result.stderr.startswith("checklist_scope: docs/checklist.toml is not valid TOML: ")
    assert "Traceback" not in result.stderr
