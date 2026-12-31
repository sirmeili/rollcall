#!/bin/sh
# nextest runs this once, before the tests (.config/nextest.toml). It makes starting the Python
# server faster, which most tests do.
set -eu

folder="${CARGO_TARGET_DIR:-$PWD/target}/python-server"
mkdir -p "$folder"

# A copy of the server's code. On Windows, Python would otherwise read each file through Docker's
# slow view of the Windows disk, for every test.
rm -rf "$folder/src"
cp -Rp ../server/src "$folder/src"

# nextest passes this on to the tests.
echo "PYTHONPATH=$folder/src" >> "$NEXTEST_ENV"
