"""The checklist's scope script, through its command line: given the previous release's tag and a
release candidate's, the record's step lines, the unmapped files and the full-run triggers."""

from conftest import MANIFEST
from scope_repo import ScopeRepo, section

PAIR = "- [ ] 1: Pair the phone with a code. (either)"
SCAN = "- [ ] 2: Tap a spool: the card shows it. (either)"
SWAP = "- [ ] 3: Install the other flavor over the top. (google, foss)"
SIGN_IN = "- [ ] 4: Sign in: Inventory shows the stock. (browser)"
STORAGE = "- [ ] 5: Encrypted storage: only hex values. (either)"


def test_a_release_that_triggers_nothing_runs_the_always_steps(repo: ScopeRepo) -> None:
    repo.write("web/README.md", "# Web, changed\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 0, result.stderr
    assert result.stdout.startswith("Scope of v1.0.1-rc.1, from v1.0.0.\n")
    assert section(result.stdout, "Steps") == [PAIR]
    assert section(result.stdout, "Sections") == ["none"]
    assert section(result.stdout, "Unmapped files") == ["none"]
    assert section(result.stdout, "Full run") == ["no"]


def test_a_triggered_section_adds_its_steps_to_the_always_steps(repo: ScopeRepo) -> None:
    repo.write("web/src/lib/phone/scan-flow.ts", "export {};\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- Scanning"]
    assert section(result.stdout, "Steps") == [PAIR, SCAN]


def test_a_class_name_covers_its_file_in_any_source_set(repo: ScopeRepo) -> None:
    repo.write("android/app/src/foss/java/io/example/TagReader.kt", "class TagReader\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- Scanning"]
    assert section(result.stdout, "Unmapped files") == ["none"]


def test_a_path_under_the_app_s_source_names_that_file(repo: ScopeRepo) -> None:
    repo.write(
        "android/app/src/main/AndroidManifest.xml",
        MANIFEST.replace("<manifest>", "<manifest a='b'>"),
    )
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- Setup"]


def test_shared_web_code_triggers_the_sections_that_use_it(repo: ScopeRepo) -> None:
    repo.write("web/package.json", "{}\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- Web app"]
    assert section(result.stdout, "Steps") == [PAIR, SIGN_IN]


def test_a_section_leaves_out_the_files_it_excepts(repo: ScopeRepo) -> None:
    repo.write("web/src/lib/phone/queue.ts", "export {};\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Unmapped files") == ["- web/src/lib/phone/queue.ts"]


def test_a_step_with_its_own_triggers_runs_only_when_they_fire(repo: ScopeRepo) -> None:
    repo.write("web/src/routes/pair/+page.svelte", "<p>Pair</p>\n")
    repo.tag("v1.0.1-rc.1")
    repo.write("android/app/src/main/java/io/example/SecureStore.kt", "class SecureStore\n")
    repo.tag("v1.0.1-rc.2")

    pair = repo.scope("v1.0.0", "v1.0.1-rc.1")
    storage = repo.scope("v1.0.1-rc.1", "v1.0.1-rc.2")

    assert section(pair.stdout, "Steps") == [PAIR]
    assert section(storage.stdout, "Steps") == [PAIR, STORAGE]
    assert section(storage.stdout, "Unmapped files") == ["none"]


def test_files_that_trigger_nothing_are_not_unmapped(repo: ScopeRepo) -> None:
    repo.write("web/src/lib/phone/queue.test.ts", "test('x', () => {});\n")
    repo.write("server/tests/test_api.py", "def test(): pass\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Unmapped files") == ["none"]
    assert section(result.stdout, "Steps") == [PAIR]


def test_an_unmapped_file_makes_a_full_run_and_is_listed(repo: ScopeRepo) -> None:
    repo.write("web/static/favicon.png", "png\n")
    repo.write("deploy/new.yaml", "x: 1\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Unmapped files") == [
        "- deploy/new.yaml",
        "- web/static/favicon.png",
    ]
    assert section(result.stdout, "Full run") == ["- unmapped files"]


def test_a_removed_file_counts_as_changed(repo: ScopeRepo) -> None:
    repo.remove("web/README.md")
    repo.write("web/src/app.ts", "export {};\n")
    repo.tag("v1.0.1-rc.1")
    repo.remove("web/src/app.ts")
    repo.tag("v1.0.1-rc.2")

    result = repo.scope("v1.0.1-rc.1", "v1.0.1-rc.2")

    assert section(result.stdout, "Sections") == ["- Web app"]


def test_a_full_run_lists_every_live_step_and_every_section(repo: ScopeRepo) -> None:
    repo.write("deploy/new.yaml", "x: 1\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- every section"]
    assert section(result.stdout, "Steps") == [PAIR, SCAN, SWAP, SIGN_IN, STORAGE]


def test_a_file_outside_the_release_s_changes_is_ignored(repo: ScopeRepo) -> None:
    repo.write(".github/workflows/ci.yml", "on: push\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Unmapped files") == ["none"]
    assert section(result.stdout, "Full run") == ["no"]


def test_the_steps_are_listed_in_run_order(repo: ScopeRepo) -> None:
    data = (repo.root / "docs/checklist.toml").read_text()
    repo.write("docs/checklist.toml", data.replace("[1, 2, 3, 4, 5]", "[4, 2, 5, 1, 3]"))
    repo.write("deploy/new.yaml", "x: 1\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Steps") == [SIGN_IN, SCAN, STORAGE, PAIR, SWAP]


def test_a_step_missing_from_the_run_order_is_an_error(repo: ScopeRepo) -> None:
    data = (repo.root / "docs/checklist.toml").read_text()
    repo.write("docs/checklist.toml", data.replace("[1, 2, 3, 4, 5]", "[1, 2, 3, 4]"))
    repo.write("deploy/new.yaml", "x: 1\n")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 1
    assert "step 5 is not in the run order in docs/checklist.toml" in result.stderr
