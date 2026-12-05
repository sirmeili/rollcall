#!/usr/bin/env bash
# Runs the emulator tests (android/emulator-tests, ADR-0030) on the running emulator or phone
# adb is connected to, against each app APK in turn: it installs the app fresh, then the test
# APK, and runs every test. It goes on to the next app APK after a failure, and fails at the
# end if any test failed. Nothing is retried. While they run, it serves the stack control
# (stack-control.py) on the host, which lets a test stop and start the end-to-end stack's
# server (deploy/test/compose.yaml).
#
#   run-emulator-tests.sh <emulator-tests APK> <app APK>... [-- <am instrument options>]
#
# The app's package is read from its APK, so a debug build runs too. The options after -- go to
# am instrument, such as `-e class <test class>` for one class or `-e serverUrl <address>` for a
# server other than the end-to-end stack on the host (http://10.0.2.2:18000).
set -euo pipefail

tests_apk=$1
shift
apks=()
while (($#)) && [[ $1 != -- ]]; do
  apks+=("$1")
  shift
done
[[ ${1:-} == -- ]] && shift
options=("$@")
if ((${#apks[@]} == 0)); then
  echo "usage: run-emulator-tests.sh <emulator-tests APK> <app APK>... [-- <am instrument options>]" >&2
  exit 2
fi

tools=$(ls -d "${ANDROID_HOME:?set ANDROID_HOME}"/build-tools/* | sort -V | tail -n 1)
runner=io.github.sirmeili.rollcall.emulatortests/androidx.test.runner.AndroidJUnitRunner

scripts=$(dirname "$0")
python3 "$scripts/stack-control.py" "$scripts/../../deploy/test/compose.yaml" &
control=$!
trap 'kill "$control" 2> /dev/null || true' EXIT

adb install -r "$tests_apk" > /dev/null
failed=()
for apk in "${apks[@]}"; do
  # Only the first line, read without closing the pipe early (see verify-release.sh).
  package=$("$tools/aapt2" dump badging "$apk" | sed -n "1s/^package: name='\([^']*\)'.*/\1/p")
  echo "== Emulator tests on $(basename "$apk") ($package)"
  adb uninstall "$package" > /dev/null 2>&1 || true
  adb install "$apk" > /dev/null
  # am instrument exits 0 whatever the tests do, so its report decides: JUnit's last line is
  # "OK (n tests)" only when every test passed, and n is 0 when none ran.
  output=$(adb shell am instrument -w -e appPackage "$package" "${options[@]}" "$runner" | tr -d '\r')
  echo "$output"
  if ! grep -qE '^OK \([1-9][0-9]* tests?\)$' <<<"$output"; then
    echo "Emulator tests failed on $(basename "$apk")" >&2
    failed+=("$(basename "$apk")")
  fi
done

if ((${#failed[@]})); then
  echo "Emulator tests failed on: ${failed[*]}" >&2
  exit 1
fi
echo "Emulator tests passed on: $(printf '%s ' "${apks[@]##*/}")"
