#!/bin/sh
# Build the server and run it. Its settings come from the environment and the .env file in the folder
# this is run from.
#
#   cd server-rs && sh dev/run.sh --listen 127.0.0.1:8000
set -eu
server=$(cd "$(dirname "$0")/.." && pwd)

# rustup looks for the pinned compiler version in the current folder.
# SQLX_OFFLINE: check the queries against .sqlx/, not the database in DATABASE_URL, which may not
# have been made yet.
(cd "$server" && SQLX_OFFLINE=true cargo build --locked)
exec "${CARGO_TARGET_DIR:-$server/target}/debug/rollcall" "$@"
