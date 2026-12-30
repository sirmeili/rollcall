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

# A new database with every table, made by the Python server's migrations.
export DATABASE_URL="sqlite:///$folder/empty.db"
PYTHONPATH=../server/src python -W ignore -c "
import os
from rollcall.db.migrate import upgrade
upgrade(os.environ['DATABASE_URL'])"

# The same file, written as sqlx wants it.
export DATABASE_URL="sqlite://$folder/empty.db"
cargo sqlx prepare "$@" -- --locked
