#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/../.."
dest=${1:-experiments/runtime_resilience/repeat.txt}
set -C
: >"$dest"
cargo build -p ar_runtime --example recovery_load --locked --release
for size in 8 64; do
    for mode in intact loss loss intact intact loss; do
        target/release/examples/recovery_load "$size" 12 "$mode" >>"$dest"
    done
done
target/release/examples/recovery_load 64 120 loss >>"$dest"
python3 experiments/runtime_resilience/check.py "$dest"
