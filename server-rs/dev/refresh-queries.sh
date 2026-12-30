#!/bin/sh
# Save what the compiler must know about the SQL queries in src/, in .sqlx/ (README.md).
#
# sqlx checks each query against the database's tables while compiling. The saved answers let CI
# and the image compile without a database. Run this after changing a query or a migration.
#
#   sh dev/refresh-queries.sh           save them
#   sh dev/refresh-queries.sh --check   only say whether the saved ones are out of date, as CI does
set -eu
cd "$(dirname "$0")/.."

folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT

# A new database with every table.
export DATABASE_URL="sqlite://$folder/empty.db"
cargo sqlx database create
cargo sqlx migrate run
cargo sqlx prepare "$@" -- --locked
