"""The scope script on lockfile changes: a change touching only dev dependencies triggers no
section, a runtime one still does, and a package both use counts as runtime."""

from pathlib import Path

import pytest
from conftest import CHECKLIST, DATA
from scope_repo import ScopeRepo, section

# `svelte` is runtime, `vitest` and `tinypool` dev, and `picocolors` used by both.
PACKAGE_LOCK = """\
{
  "name": "web",
  "lockfileVersion": 3,
  "requires": true,
  "packages": {
    "": {
      "name": "web",
      "dependencies": {
        "svelte": "5.0.0"
      },
      "devDependencies": {
        "vitest": "4.1.0"
      }
    },
    "node_modules/picocolors": {
      "version": "1.1.0"
    },
    "node_modules/svelte": {
      "version": "5.0.0",
      "dependencies": {
        "picocolors": "^1.1.0"
      }
    },
    "node_modules/tinypool": {
      "version": "1.0.0",
      "dev": true
    },
    "node_modules/vitest": {
      "version": "4.1.0",
      "dev": true,
      "dependencies": {
        "picocolors": "^1.1.0",
        "tinypool": "^1.0.0"
      }
    }
  }
}
"""

# `picocolors` is in both lists.
PACKAGE_JSON = """\
{
  "name": "web",
  "dependencies": {
    "picocolors": "^1.1.0",
    "svelte": "5.0.0"
  },
  "devDependencies": {
    "@capacitor/cli": "8.6.0",
    "picocolors": "^1.1.0",
    "vitest": "4.1.0"
  }
}
"""

CAPACITOR = """
[[full_run]]
name = "a Capacitor upgrade"
kind = "lines"
files = ["web/package.json"]
match = '"@capacitor/'
"""

WEB_APP = ["- Web app"]


@pytest.fixture
def deps_repo(tmp_path: Path) -> ScopeRepo:
    """A repository whose `v1.0.0` holds the lockfiles, each one naming the Web app section."""
    repo = ScopeRepo(tmp_path)
    repo.write("docs/checklist.md", CHECKLIST)
    data = DATA.replace(
        'files = ["web/package.json"]', 'files = ["web/package.json", "web/package-lock.json"]'
    )
    assert data.count("package-lock.json") == 1
    repo.write("docs/checklist.toml", data + CAPACITOR)
    repo.write("web/package.json", PACKAGE_JSON)
    repo.write("web/package-lock.json", PACKAGE_LOCK)
    repo.tag("v1.0.0")
    return repo


def scope_sections(repo: ScopeRepo) -> list[str]:
    repo.tag("v1.0.1-rc.1")
    result = repo.scope("v1.0.0", "v1.0.1-rc.1")
    assert result.returncode == 0, result.stderr
    assert section(result.stdout, "Unmapped files") == ["none"]
    return section(result.stdout, "Sections")


def test_a_package_lock_change_to_dev_packages_only_triggers_nothing(deps_repo: ScopeRepo) -> None:
    lock = PACKAGE_LOCK.replace('"vitest": "4.1.0"', '"vitest": "4.1.1"')
    lock = lock.replace('"version": "4.1.0"', '"version": "4.1.1"')
    lock = lock.replace('"version": "1.0.0"', '"version": "1.0.1"')
    assert lock.count("4.1.1") == 2
    deps_repo.write("web/package-lock.json", lock)

    assert scope_sections(deps_repo) == ["none"]


def test_a_package_lock_change_to_a_runtime_package_triggers_its_sections(
    deps_repo: ScopeRepo,
) -> None:
    lock = PACKAGE_LOCK.replace('"svelte": "5.0.0"', '"svelte": "5.0.1"')
    deps_repo.write("web/package-lock.json", lock.replace('"5.0.0"', '"5.0.1"'))

    assert scope_sections(deps_repo) == WEB_APP


def test_a_package_lock_package_both_runtime_and_dev_use_counts_as_runtime(
    deps_repo: ScopeRepo,
) -> None:
    deps_repo.write("web/package-lock.json", PACKAGE_LOCK.replace('"1.1.0"', '"1.1.1"'))

    assert scope_sections(deps_repo) == WEB_APP


def test_a_package_lock_package_that_turns_runtime_triggers_its_sections(
    deps_repo: ScopeRepo,
) -> None:
    lock = PACKAGE_LOCK.replace('"version": "1.0.0",\n      "dev": true', '"version": "1.0.0"')
    assert lock != PACKAGE_LOCK
    deps_repo.write("web/package-lock.json", lock)

    assert scope_sections(deps_repo) == WEB_APP


def test_a_package_json_change_to_dev_dependencies_only_triggers_nothing(
    deps_repo: ScopeRepo,
) -> None:
    deps_repo.write("web/package.json", PACKAGE_JSON.replace('"4.1.0"', '"4.1.1"'))

    assert scope_sections(deps_repo) == ["none"]


def test_a_package_json_change_to_dependencies_triggers_its_sections(deps_repo: ScopeRepo) -> None:
    deps_repo.write("web/package.json", PACKAGE_JSON.replace('"5.0.0"', '"5.0.1"'))

    assert scope_sections(deps_repo) == WEB_APP


def test_a_package_json_dev_dependency_runtime_code_uses_counts_as_runtime(
    deps_repo: ScopeRepo,
) -> None:
    deps_repo.write(
        "web/package.json",
        PACKAGE_JSON.replace(
            '"picocolors": "^1.1.0",\n    "vitest"', '"picocolors": "^1.1.1",\n    "vitest"'
        ),
    )

    assert scope_sections(deps_repo) == WEB_APP


def test_a_package_json_change_outside_its_dependencies_triggers_its_sections(
    deps_repo: ScopeRepo,
) -> None:
    deps_repo.write("web/package.json", PACKAGE_JSON.replace('"web"', '"rollcall-web"'))

    assert scope_sections(deps_repo) == WEB_APP


def test_a_dev_only_capacitor_upgrade_still_runs_the_whole_checklist(deps_repo: ScopeRepo) -> None:
    deps_repo.write("web/package.json", PACKAGE_JSON.replace('"8.6.0"', '"8.7.0"'))
    deps_repo.tag("v1.0.1-rc.1")

    result = deps_repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Full run") == ["- a Capacitor upgrade: web/package.json"]
    assert section(result.stdout, "Sections") == ["- every section"]


def test_a_package_lock_change_outside_its_packages_triggers_its_sections(
    deps_repo: ScopeRepo,
) -> None:
    deps_repo.write("web/package-lock.json", PACKAGE_LOCK.replace('"web"', '"rollcall-web"'))

    assert scope_sections(deps_repo) == WEB_APP


def test_a_package_lock_that_does_not_parse_triggers_its_sections(deps_repo: ScopeRepo) -> None:
    deps_repo.write("web/package-lock.json", PACKAGE_LOCK + "}")

    assert scope_sections(deps_repo) == WEB_APP
