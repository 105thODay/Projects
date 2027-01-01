#!/usr/bin/env bash
# Run from anywhere in an unmodified checkout with a new directory for output.
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
mkdir "${1:?supply a new scratch directory outside the source tree}"
work=$(cd "$1" && pwd)
cd "$src"
export OPENBLAS_NUM_THREADS=1
bash build.sh "$work"
g++ -std=c++17 -O2 -ffp-contract=off -Wall -Wextra -I../.. checks.cpp -o "$work/checks"
"$work/checks"
python3 test.py "$work/trial"
python3 run.py "$work" tune pilot test stress sweep smooth -j "${JOBS:-4}"
python3 audit.py "$work" -j "${JOBS:-4}"
python3 collect.py "$work" "$work/results"
python3 analyze.py "$work/results"
python3 charts.py "$work/results"
echo "Outputs in $work/results"
