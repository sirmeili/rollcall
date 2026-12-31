"""The scope script's check mode, run on each pull request: it fails when the pull request changes
an app, web, server or deploy file that no section names and that doesn't trigger nothing."""

from scope_repo import ScopeRepo


def test_a_new_file_no_section_names_fails_and_is_named(repo: ScopeRepo) -> None:
    repo.write("server/src/rollcall/printer.py", "PRINTER = 1\n")
    repo.tag("pr")

    result = repo.check("v1.0.0", "pr")

    assert result.returncode == 1
    assert "- server/src/rollcall/printer.py" in result.stdout.splitlines()


def test_run_in_scripts_as_ci_does_it_still_sees_the_whole_repository(repo: ScopeRepo) -> None:
    repo.write("server/src/rollcall/printer.py", "PRINTER = 1\n")
    repo.write("scripts/tool.py", "TOOL = 1\n")
    repo.tag("pr")

    result = repo.check("v1.0.0", "pr", folder="scripts")

    assert result.returncode == 1
    assert "- server/src/rollcall/printer.py" in result.stdout.splitlines()


def test_test_files_docs_and_other_files_that_trigger_nothing_pass(repo: ScopeRepo) -> None:
    repo.write("web/src/lib/api/client.test.ts", "test('x', () => {});\n")
    repo.write("server/tests/test_printer.py", "def test_x(): pass\n")
    repo.write("web/docs/guide.md", "# Guide\n")
    repo.tag("pr")

    result = repo.check("v1.0.0", "pr")

    assert result.returncode == 0, result.stdout + result.stderr
    assert result.stdout == "Every changed file is mapped in docs/checklist.toml.\n"


def test_a_binary_file_is_mapped_without_being_read_as_text(repo: ScopeRepo) -> None:
    photo = repo.root / "server/tests/data/photo.png"
    photo.parent.mkdir(parents=True, exist_ok=True)
    photo.write_bytes(b"\x89PNG\r\n\x1a\n\xff\xfe")
    repo.tag("pr")

    result = repo.check("v1.0.0", "pr")

    assert result.returncode == 0, result.stdout + result.stderr
    assert result.stdout == "Every changed file is mapped in docs/checklist.toml.\n"


def test_only_the_pull_request_s_own_changes_count(repo: ScopeRepo) -> None:
    repo.git("checkout", "--quiet", "-b", "pr")
    repo.write("server/src/rollcall/webapp.py", "APP = 1\n")
    repo.tag("pr-head")
    repo.git("checkout", "--quiet", "main")
    repo.write("server/src/rollcall/printer.py", "PRINTER = 1\n")
    repo.tag("main-head")

    result = repo.check("main-head", "pr-head")

    assert result.returncode == 0, result.stdout + result.stderr


def test_an_unknown_commit_fails_with_its_name(repo: ScopeRepo) -> None:
    result = repo.check("v1.0.0", "no-such-branch")

    assert result.returncode == 1
    assert result.stderr == "checklist_scope: no tag or commit named no-such-branch\n"


def test_a_data_file_that_isn_t_toml_fails_without_a_traceback(repo: ScopeRepo) -> None:
    repo.write("docs/checklist.toml", "always = [1\n")
    repo.tag("pr")

    result = repo.check("v1.0.0", "pr")

    assert result.returncode == 1
    assert result.stderr.startswith("checklist_scope: docs/checklist.toml is not valid TOML: ")
    assert "Traceback" not in result.stderr


def test_a_data_file_missing_a_table_fails_with_its_name(repo: ScopeRepo) -> None:
    data = (repo.root / "docs/checklist.toml").read_text()
    repo.write("docs/checklist.toml", data.replace("changes = ", "renamed = "))
    repo.tag("pr")

    result = repo.check("v1.0.0", "pr")

    assert result.returncode == 1
    assert result.stderr == "checklist_scope: docs/checklist.toml has no 'changes'\n"


def test_a_new_file_a_section_names_passes(repo: ScopeRepo) -> None:
    repo.write("android/app/src/main/java/io/example/TagWriter.kt", "class TagWriter\n")
    repo.write("server/src/rollcall/webapp.py", "APP = 1\n")
    repo.tag("pr")

    result = repo.check("v1.0.0", "pr")

    assert result.returncode == 0, result.stdout + result.stderr
