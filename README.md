# Working notes for #306 (Move the server to Rust)

Not part of the app. **Never merge this branch.** It has what the first orchestrator kept outside the repo. The state of the work is in the handover comment on #306.

- `notes/implementer.md`: the rules that every ticket's implementer got. Give them to the next ones too.
- `notes/<ticket>.md`: what each ticket left for later ones. `<ticket>-run-against-python.txt`: evidence of the run against Python.
- `notes/457-draft/`: a draft for #457 that was never compiled. Read `notes/457.md` first.
- `scripts/run-merge-check.sh [web]`: the merge check, all parts side by side (about 12 minutes). Add `web` if the ticket changed `web/`.
- `scripts/e2e-check.sh`: the browser tests, and the release ones against a built image. Run it after the merge check, not beside it. Its release part uses the `rollcall-release` stack and refuses to run beside a `rollcall-candidate` one.
- `scripts/ages.py <Cargo.lock>`: each crate's age, licence and known advisories.

In the notes, `handover:/` and "scratchpad" stand for a folder outside the repo: copy this branch's files to one, and give its path to the implementers.

## Setting up a PC

The scripts are for Git Bash on Windows with Docker.

1. The integration branch in its own worktree: `git worktree add C:/repos/rollcall-306 feat/306-rust-server`, then `export INTEGRATION=C:/repos/rollcall-306`.
2. The development image, which the scripts and notes call `rc463-dev`: build `server-rs/dev/Dockerfile` as `server-rs/README.md` says, with that tag.
3. The Docker volumes (`rc445-cargo` for the crates, `rc306-*` for builds) are made when first used. A ticket's volumes are `rc<ticket>-target` and `rc<ticket>-venv`: 20 to 40 GB each, so remove them once the ticket is merged.

## How a ticket goes

1. A worktree and branch `feat/<n>-<slug>-rust` from the integration branch's tip.
2. An implementer with `implementer.md`, the notes of the tickets it builds on, the slice, and what to watch for.
3. Read its whole diff beside the Python code it replaces. Then merge it with `--no-ff`, `Merge #<n>: ...`.
4. `run-merge-check.sh`, then `e2e-check.sh`. If both pass: push, tick the ticket in PR #509's body and update its evidence line. If one fails: `docs/agents/implement-spec.md` says what to do.
5. Look at CI after the push. Two tests have failed only there, both by a race in the test itself. Look for that first.
