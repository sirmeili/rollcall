#!/bin/sh
# Build the program and run one of its command-line tools, in the folder this is run from. In the
# image each tool is a link to the program too.
#
#   sh dev/run-tool.sh rc-sim generate black.bin
set -eu
server=$(cd "$(dirname "$0")/.." && pwd)
tool=$1
shift

# As in run.sh.
(cd "$server" && SQLX_OFFLINE=true cargo build --locked --quiet)
folder="${CARGO_TARGET_DIR:-$server/target}/debug"
ln -sf rollcall "$folder/$tool"
exec "$folder/$tool" "$@"
