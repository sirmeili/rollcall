"""The scope script on the real web dependency files and checklist data: the packages the web
bundle ships are runtime dependencies, so a bump to one triggers sections, and a build or test
tool's bump triggers nothing."""

import json
from pathlib import Path

import pytest
from scope_repo import ScopeRepo, section

ROOT = Path(__file__).resolve().parents[2]
FILES = ["docs/checklist.md", "docs/checklist.toml", "web/package.json", "web/package-lock.json"]


@pytest.fixture
def real_repo(tmp_path: Path) -> ScopeRepo:
    repo = ScopeRepo(tmp_path)
    for path in FILES:
        repo.write(path, (ROOT / path).read_text())
    repo.tag("v1.0.0")
    return repo


def bump(repo: ScopeRepo, package: str) -> None:
    """A new patch version of `package` in both web dependency files, with nothing else changed."""
    manifest = json.loads((ROOT / "web/package.json").read_text())
    table = "dependencies" if package in manifest.get("dependencies", {}) else "devDependencies"
    old = manifest[table][package]
    new = f"{old.rsplit('.', 1)[0]}.{int(old.rsplit('.', 1)[1]) + 1}"
    manifest[table][package] = new
    repo.write("web/package.json", json.dumps(manifest, indent=2) + "\n")
    lock = json.loads((ROOT / "web/package-lock.json").read_text())
    lock["packages"][""][table][package] = new
    lock["packages"][f"node_modules/{package}"]["version"] = new
    repo.write("web/package-lock.json", json.dumps(lock, indent=2) + "\n")
    repo.tag("v1.0.1-rc.1")


def test_a_svelte_bump_triggers_the_sections_that_use_the_web_code(real_repo: ScopeRepo) -> None:
    bump(real_repo, "svelte")

    result = real_repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 0, result.stderr
    assert section(result.stdout, "Full run") == ["no"]
    assert "- Web app" in section(result.stdout, "Sections")


def test_a_test_tool_bump_triggers_nothing(real_repo: ScopeRepo) -> None:
    bump(real_repo, "vitest")

    result = real_repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 0, result.stderr
    assert section(result.stdout, "Sections") == ["none"]
    assert section(result.stdout, "Unmapped files") == ["none"]


def test_a_capacitor_bump_runs_the_whole_checklist(real_repo: ScopeRepo) -> None:
    bump(real_repo, "@capacitor/core")

    result = real_repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Full run") == ["- a Capacitor upgrade: web/package.json"]
