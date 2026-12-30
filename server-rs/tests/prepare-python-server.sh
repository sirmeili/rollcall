#!/bin/sh
# nextest runs this once, before the tests (.config/nextest.toml). It makes starting the Python
# server faster, which most tests do, and makes the databases tests/schema.rs starts from.
set -eu

folder="${CARGO_TARGET_DIR:-$PWD/target}/python-server"
mkdir -p "$folder"

# A copy of the server's code. On Windows, Python would otherwise read each file through Docker's
# slow view of the Windows disk, for every test.
rm -rf "$folder/src"
cp -Rp ../server/src "$folder/src"
export PYTHONPATH="$folder/src"

# Databases as release 1.4.0 left them. They are made again when the code they come from changes.
version=$(cat tests/databases_of_1_4_0.py "$folder"/src/rollcall/migrations/versions/*.py | cksum | cut -d ' ' -f 1)
databases="$folder/1.4.0-$version"
if [ ! -d "$databases" ]; then
    rm -rf "$folder"/1.4.0-*
    python -W ignore tests/databases_of_1_4_0.py "$folder/1.4.0-new"
    mv "$folder/1.4.0-new" "$databases"
fi

# nextest passes these on to the tests.
echo "PYTHONPATH=$PYTHONPATH" >> "$NEXTEST_ENV"
echo "DATABASES_OF_1_4_0=$databases" >> "$NEXTEST_ENV"
