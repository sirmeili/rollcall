# Working notes for #306 (Move the server to Rust)

Not part of the app. **Never merge this branch.** It has what the orchestrators kept outside the repo. The state of the work is in the latest handover comment on #306.

- `notes/implementer.md`: the rules that every ticket's implementer got. Give them to the next ones too, with the paragraph for the PC they run on (`notes/linux.md` is the Linux one).
- `notes/<ticket>.md`: what each ticket left for later ones. `<ticket>-run-against-python.txt` and `work-<ticket>-*.txt`: evidence of the runs against Python. `work-465-removed-pytests.txt`: every pytest #465 removed and what covers it now.
- `notes/flaky.md`: every flaky test so far, for the final report. One needs a real fix (see there).
- `notes/replan.md`: the ticket order after the spike.
- `notes/457-draft/`: the draft #457 started from. #457 is merged; kept for reference only.
- `scripts/run-merge-check.sh [web]`, `scripts/merge-check.sh`: the merge check on Windows (Git Bash and Docker).
- `scripts/linux/`: the same on Linux. `rs.sh <ticket> <worktree> "<command>"` runs a command in the dev image with the ticket's volumes; `merge-check.sh <integration worktree> [web]` runs the merge check one part after another; `watch-segv.sh` lists kernel segfaults since boot.
- `scripts/e2e-check.sh`: the browser tests, and the release ones against a built image. Run it after the merge check, not beside it. Its release part uses the `rollcall-release` stack and refuses to run beside a `rollcall-candidate` one.
- `scripts/ages.py <Cargo.lock>`: each crate's age, licence and known advisories.

In the notes, `handover:/`, "scratchpad" and `/home/sirmeili/rollcall-306-scratch` stand for a folder outside the repo: copy this branch's files to one, and give its path to the implementers.

## Setting up a PC

On Windows, the scripts in `scripts/` are for Git Bash with Docker. On Linux, use `scripts/linux/` and edit `MAIN` in `rs.sh` to the main checkout's path.

1. The integration branch in its own worktree: `git worktree add <path>/rollcall-306 feat/306-rust-server` (on Windows also `export INTEGRATION=<that path>`).
2. The development image: build `server-rs/dev/Dockerfile` as `server-rs/README.md` says. The Windows scripts call it `rc463-dev`, the Linux ones `rc306-dev`.
3. The Docker volumes (the shared crate registry, `rc306-*` for the merge check) are made when first used. A ticket's volumes are `rc<ticket>-target` and `rc<ticket>-venv`: 20 to 40 GB each, so remove them once the ticket is merged.

## How a ticket goes

1. A worktree and branch `feat/<n>-<slug>-rust` from the integration branch's tip.
2. An implementer with `implementer.md`, the PC's paragraph, the notes of the tickets it builds on, the slice, and what to watch for.
3. A review: a separate read-only agent compares the ticket's Rust, line by line, with the Python it deletes, and lists real differences. It found something in every ticket since #457. The implementer fixes them forward; anything that isn't a plain match with Python goes to the owner, and each decision is recorded on the ticket.
4. Merge it with `--no-ff`, `Merge #<n>: ...`, and run the merge check. Then push, tick the ticket in PR #509's body and update its evidence line. If the check fails, `docs/agents/implement-spec.md` says what to do.
5. Look at CI after the push. The tests that failed only there were races in the test itself: look for that first.
