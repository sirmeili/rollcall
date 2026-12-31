# Rules for every implementer on spec #306

You build ONE ticket on your own branch in your own worktree. The orchestrator merges it. The owner has said go (#447).

**Read first:** `AGENTS.md`, your ticket and spec #306 (`gh issue view N -R sirmeili/rollcall --comments`), `docs/agents/implement-spec.md`, `CODING_STANDARDS.md`, `server-rs/README.md`, `server/README.md`, ADR-0033 and ADR-0034, and the other notes in this folder (`446.md` has the pattern for moving a route, and traps).

**Start:** confirm your worktree is clean and its HEAD contains the tip of `feat/306-rust-server`. Call the Skill tool with `mattpocock-skills:tdd` and build that way.

**Scope:** the issue is the contract. Nothing it doesn't describe. If it is ambiguous, or needs a decision, a new dependency exception, or a change to another ticket: stop that part and report the question with your recommendation; don't decide it yourself. Never touch other worktrees, the main checkout, GitHub issues/PRs, or push.

**Behaviour must not change**: status codes, JSON, error bodies, headers, database contents.

**Tests:** never weaken one to get green. A pytest file is deleted only once the same behaviour is covered by a test you ran against Python and then against Rust. Keep a list: each removed/edited pytest test and what covers it now.

**Commits:** small and logical, plain English messages, ending with
`Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>`. No `Closes` lines.

**Before removing Python code:** search the whole repo for its users, not only `server/`, including `web/e2e/seed.py`.

**This PC:** Windows; Rust runs in Linux containers. Image `rc463-dev:latest` has the tools (with OpenSSL) (rebuild under your own tag only if server-rs/dev/Dockerfile changes). Share `rc445-cargo` for the registry; use your OWN volumes `rc<ticket>-target` and `rc<ticket>-venv`, and name every container, image and volume `rc<ticket>-*`. In Git Bash set `MSYS_NO_PATHCONV=1` for `docker -v`. Other agents work at the same time: at most 8 test processes and 8 build jobs. Never remove or stop Docker objects, processes or worktrees you didn't create; never overwrite `rollcall:test`, `rollcall:dev`, `rollcall-spike:447`. Remove your containers when done; leave your volumes.
Run commands over 2 minutes in the background. Split slow suites into independent parts.

**Dependencies:** a release must be at least 7 days old with no known advisory, and its licence allowed in `deny.toml`. Check ages (`ages.py` in the scratchpad beside this folder). Anything else is a question for the owner.

**Ticket gate, coverage off, before you report:**
- server-rs changed: `cargo fmt --check`; `cargo clippy --all-targets --locked -- -D warnings`; `cargo deny --locked check`; `sh dev/refresh-queries.sh --check`; `cargo nextest run --locked` (all of it: shared code changed), and changed-file coverage with `cargo llvm-cov nextest --locked --show-missing-lines`.
- server changed: `uv run ruff check`, `uv run ruff format --check`, and `uv run pytest <affected files> --no-cov` (the whole suite, `uv run pytest --no-cov`, if fixtures, migrations, config or dependencies changed), and changed-file coverage.
- web, scripts, Docker or CI changed: that area README's list, or a build of the image under your own tag.
- merge the tip of `feat/306-rust-server` into your branch before the gate.

**The final gate starts clean:** delete `$CARGO_TARGET_DIR/python-server` before the Rust tests. What the set-up script left there once hid that it no longer ran.

**Notes:** write what later tickets need to `notes/<ticket>.md` in this folder, short.

**Report** (final message, short): branch and tip; what changed and where; each acceptance criterion with its evidence; gate commands with counts and the commit; tests removed/edited and why; flaky tests; anything different from Python; questions; Docker leftovers.

**Deleting:** never delete by wildcard outside your own worktree. Keep your scratch files in a folder you made, `<scratchpad>/work-<ticket>/`, not in `/tmp` or `%TEMP%`, and list what a delete would match before running it.

**While #455, #456 and #457 are built at the same time:** at most 6 test processes and 6 build jobs each. All three touch `app.rs`, `print_requests/mod.rs`, `tests/module_boundary.rs`, `tests/both_servers.rs`, `tests/api/requests/front_door.py` and the READMEs: keep edits there small and in place, so that the merges stay easy. #455 owns `files.rs`, `upload.rs` and `model_details.rs`; #456 owns `photos.rs`; #457 owns `print_jobs.rs`, `printing.rs` and `collections.rs`. If you need a change in another's file, make the smallest one and say so in your report.
