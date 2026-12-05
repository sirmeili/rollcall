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
#
# Each app APK is also copied to the emulator, and the run on it is told its path (thisApk) and
# the next APK's (otherApk), so step 42 installs the other flavor over the top and back. With
# EMULATOR_TESTS_OUTPUT set to a folder, it copies the screenshots each run saved (step 69's,
# when it doesn't match) into <folder>/<APK's name>/.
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
tests_package=io.github.sirmeili.rollcall.emulatortests
runner=$tests_package/androidx.test.runner.AndroidJUnitRunner
screenshots=/sdcard/Android/data/$tests_package/files/screenshots

scripts=$(dirname "$0")
python3 "$scripts/stack-control.py" "$scripts/../../deploy/test/compose.yaml" &
control=$!
trap 'kill "$control" 2> /dev/null || true' EXIT

adb install -r "$tests_apk" > /dev/null
on_device=()
for i in "${!apks[@]}"; do
  on_device+=("/data/local/tmp/rollcall-app-$i.apk")
  adb push "${apks[$i]}" "${on_device[$i]}" > /dev/null
done
failed=()
for i in "${!apks[@]}"; do
  apk=${apks[$i]}
  swap=(-e thisApk "${on_device[$i]}")
  if ((${#apks[@]} > 1)); then
    swap+=(-e otherApk "${on_device[$(((i + 1) % ${#apks[@]}))]}")
  fi
  # Only the first line, read without closing the pipe early (see verify-release.sh).
  package=$("$tools/aapt2" dump badging "$apk" | sed -n "1s/^package: name='\([^']*\)'.*/\1/p")
  echo "== Emulator tests on $(basename "$apk") ($package)"
  adb uninstall "$package" > /dev/null 2>&1 || true
  adb install "$apk" > /dev/null
  adb shell rm -rf "$screenshots"
  # am instrument exits 0 whatever the tests do, so its report decides: JUnit's last line is
  # "OK (n tests)" only when every test passed, and n is 0 when none ran.
  output=$(adb shell am instrument -w -e appPackage "$package" "${swap[@]}" "${options[@]}" "$runner" | tr -d '\r')
  echo "$output"
  if [[ -n ${EMULATOR_TESTS_OUTPUT:-} ]] && adb shell ls "$screenshots" > /dev/null 2>&1; then
    mkdir -p "$EMULATOR_TESTS_OUTPUT/$(basename "$apk")"
    adb pull "$screenshots/." "$EMULATOR_TESTS_OUTPUT/$(basename "$apk")/" > /dev/null
  fi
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
