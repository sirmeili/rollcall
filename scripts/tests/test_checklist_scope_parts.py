"""The scope script on a file whose parts trigger, rather than the whole file:
`android/app/build.gradle` in the small checklist."""

from conftest import CHECKLIST, DATA, GRADLE
from scope_repo import ScopeRepo, section


def test_a_change_inside_a_section_s_block_triggers_that_section(repo: ScopeRepo) -> None:
    repo.write("android/app/build.gradle", GRADLE.replace('"distribution"', '"store"'))
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- Flavors"]
    assert section(result.stdout, "Unmapped files") == ["none"]
    assert section(result.stdout, "Full run") == ["no"]


def test_a_section_whose_steps_are_all_retired_still_names_its_files(repo: ScopeRepo) -> None:
    # As the Flavors section once step 42 moved to the emulator tests: its triggers stay, so a
    # change to them is mapped, not a full run, and it adds no step to the record.
    repo.write("docs/checklist.md", CHECKLIST.replace("3. `[both]` Install", "3. Retired: Install"))
    data = DATA.replace("run_order = [1, 2, 3, 4, 5]", "run_order = [1, 2, 4, 5]")
    repo.write("docs/checklist.toml", data.replace('[sections.steps]\n3 = "both"\n', ""))
    repo.write("android/app/build.gradle", GRADLE.replace('"distribution"', '"store"'))
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert result.returncode == 0, result.stderr
    assert section(result.stdout, "Sections") == ["- Flavors"]
    assert section(result.stdout, "Unmapped files") == ["none"]
    assert section(result.stdout, "Full run") == ["no"]
    assert section(result.stdout, "Steps") == ["- [ ] 1: Pair the phone with a code. (either)"]


def test_a_change_inside_a_part_that_triggers_nothing_triggers_nothing(repo: ScopeRepo) -> None:
    repo.write("android/app/build.gradle", GRADLE.replace("println variant.name", "println 1"))
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["none"]
    assert section(result.stdout, "Unmapped files") == ["none"]


def test_a_change_outside_every_part_is_unmapped_with_its_lines(repo: ScopeRepo) -> None:
    changed = GRADLE.replace("versionCode 1", "versionCode 2")
    repo.write("android/app/build.gradle", changed.replace("dimension", "dimension2"))
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Unmapped files") == [
        "- android/app/build.gradle (line 4, removed line 4)"
    ]
    assert section(result.stdout, "Full run") == ["- unmapped files"]


def test_a_removed_line_is_placed_in_the_previous_file(repo: ScopeRepo) -> None:
    repo.write(
        "android/app/build.gradle", GRADLE.replace('            dimension "distribution"\n', "")
    )
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- Flavors"]
    assert section(result.stdout, "Unmapped files") == ["none"]


def test_a_removed_file_s_lines_are_placed_in_the_previous_file(repo: ScopeRepo) -> None:
    repo.remove("android/app/build.gradle")
    repo.tag("v1.0.1-rc.1")

    result = repo.scope("v1.0.0", "v1.0.1-rc.1")

    assert section(result.stdout, "Sections") == ["- every section"]
    assert section(result.stdout, "Unmapped files") == [
        "- android/app/build.gradle (removed lines 1-4, 10-11)"
    ]


def test_an_added_file_s_lines_are_placed_in_the_new_file(repo: ScopeRepo) -> None:
    repo.remove("android/app/build.gradle")
    repo.tag("v1.0.1-rc.1")
    repo.write("android/app/build.gradle", GRADLE)
    repo.tag("v1.0.1-rc.2")

    result = repo.scope("v1.0.1-rc.1", "v1.0.1-rc.2")

    assert section(result.stdout, "Unmapped files") == [
        "- android/app/build.gradle (lines 1-4, 10-11)"
    ]
