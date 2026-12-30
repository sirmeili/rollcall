#!/bin/sh
# Build the front door and run it, with the Python server behind it: the whole server, as in the
# image. Its settings come from the environment and the .env file in the folder this is run from.
#
#   cd server && sh ../server-rs/dev/run.sh --listen 127.0.0.1:8000
set -eu
front_door=$(cd "$(dirname "$0")/.." && pwd)

# rustup looks for the pinned compiler version in the current folder.
# SQLX_OFFLINE: check the queries against .sqlx/, not the database in DATABASE_URL, which may not
# have been made yet.
(cd "$front_door" && SQLX_OFFLINE=true cargo build --locked)
# uv puts the Python server's environment on the PATH.
exec uv run --locked --project "$front_door/../server" \
    "${CARGO_TARGET_DIR:-$front_door/target}/debug/rollcall" "$@"
