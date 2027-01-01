# This PC (Linux), in place of implementer.md's "This PC" paragraph

Linux, 4 cores, 11 GB RAM, ~65 GB free disk. One implementer at a time. Rust, uv and Python are only in the
dev image `rc306-dev` (built from server-rs/dev/Dockerfile). Run every Rust or server command through
`/home/sirmeili/rollcall-306-scratch/linux/rs.sh <ticket> <your worktree> "<command>"` (cwd server-rs/; `cd ../server` for
Python). It mounts the shared registry `rc306-cargo` and your own `rc<ticket>-target` / `rc<ticket>-venv`
volumes, and gives the files back to the host user. Before the Rust tests: `uv sync --locked --directory ../server -q`.
Use `--build-jobs 4 --test-threads 6` for nextest and `-j 4` for clippy. Run one suite at a time (memory).
git runs fine on the host. Never remove Docker objects you didn't create; remove your containers when done.

**This VM's compiler crashes now and then** (rustc or LLVM segfaults, a fault of the machine, not the code).
A build that fails with a segfault, "signal: 11" or an internal compiler error: run the same command again.
If a test binary crashes oddly, delete that binary and build it again. Report how often it happened.
The full Rust suite with coverage is CI's job here (owner's decision, 2026-12-31); run what your ticket changes,
and the full Rust suite once at the end if it builds.
