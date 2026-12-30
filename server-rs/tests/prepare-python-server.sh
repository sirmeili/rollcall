#!/bin/sh
# nextest runs this once, before the tests (.config/nextest.toml). It makes starting the Python
# server faster, which most tests do. Without it they still pass, only more slowly.
set -eu

folder="${CARGO_TARGET_DIR:-$PWD/target}/python-server"
mkdir -p "$folder"

# A copy of the server's code. On Windows, Python would otherwise read each file through Docker's
# slow view of the Windows disk, for every test.
rm -rf "$folder/src"
cp -Rp ../server/src "$folder/src"
export PYTHONPATH="$folder/src"

# An empty database, already migrated: each test copies it instead of running every migration.
# It is made again when a migration changes.
version=$(cat "$folder"/src/rollcall/migrations/versions/*.py | cksum | cut -d ' ' -f 1)
database="$folder/empty-$version.db"
if [ ! -f "$database" ]; then
    rm -f "$folder"/empty-*
    python -W ignore -c "
import sys
from rollcall.db.migrate import upgrade
upgrade('sqlite:///' + sys.argv[1])" "$folder/empty-new.db"
    mv "$folder/empty-new.db" "$database"
fi

# nextest passes these on to the tests.
echo "PYTHONPATH=$PYTHONPATH" >> "$NEXTEST_ENV"
echo "EMPTY_DATABASE=$database" >> "$NEXTEST_ENV"
