# Scripts

The repository's own scripts, each standard-library Python run with `uv run scripts/<script>.py`:

- `checklist_scope.py` prints a release candidate's checklist scope, and with `--check` fails a pull request that changes a file no checklist section names ([docs/releasing.md, Checklist](../docs/releasing.md#checklist)). Its code is in `checklist/`.

This project also lints and tests the emulator tests' stack control, `android/scripts/stack-control.py` ([android/README.md](../android/README.md#emulator-tests)).

## Commands

The scripts need Python 3.12 and [uv](https://docs.astral.sh/uv/). Run these from `scripts/` before requesting a review. CI runs the same checks on every PR, and on every merge to `main`.

```sh
uv sync --locked                                                       # Install the test tools
uv run ruff check . ../android/scripts/stack-control.py                # Lint
uv run ruff format --check . ../android/scripts/stack-control.py       # Check formatting
uv run pytest                                                          # Run tests with the 90% coverage gate
uv run checklist_scope.py --check origin/main HEAD                     # Check every changed file is mapped
```

The tests run each script in a subprocess, which coverage measures too. CI runs the `--check` mode on pull requests only, against the pull request's base.

Inner loop, with coverage off: `uv run pytest <test files> --no-cov`.

Changed-file coverage, without the 90% gate: `uv run pytest <test files> -o addopts="" --cov=<module> --cov-branch --cov-report=term-missing`, with one `--cov` per changed module (for example `--cov=checklist.scope --cov=checklist_scope`). Clearing `addopts` stops `pyproject.toml` from measuring every script. The stack control isn't measured: its tests run it, but coverage covers `scripts/` only.
