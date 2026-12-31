#!/usr/bin/env bash
# Build the experiment against a disposable copy of the C++ reference.
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
ref=$(cd "$src/../.." && pwd)
mkdir -p "${1:?provide a build directory}"
cd "$1"
stage=$(mktemp -d ./build.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
cp "$ref"/*.{cpp,hpp} "$stage/"
cp "$src/main.cpp" "$stage/"
(
    cd "$stage"
    patch --batch --fuzz=0 -p1 < "$src/simulator.patch"
    sources=(alignment corpus cot_codec doe_config rolling_ledger trace_writer wifi_channel simulation main)
    printf '%s\n' "${sources[@]}" | xargs -P "${JOBS:-3}" -n1 bash -ec '
        g++ -std=c++17 -O3 -ffp-contract=off -Wall -Wextra -I"$1" -I. -c "$2.cpp"
    ' _ "$src"
    g++ ./*.o -o trial
)
mv "$stage/trial" trial
