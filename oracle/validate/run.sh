#!/usr/bin/env bash
# Timings include validate alone. A row includes all points, in order, and raw f32 height bits.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-validate.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
oracle/reference_program.sh oracle/validate/main.cpp "$work/reference"
cargo build --release --jobs 3 --example print_validate_replay
ulimit -v 4000000
export RAYON_NUM_THREADS=1
cpu=$(awk '/^Cpus_allowed_list:/ {split($2, ids, /[-,]/); print ids[1]}' /proc/self/status)
for seed in "${1:-1841}" "${2:-7297}"; do
    echo "seed $seed"
    python3 oracle/validate/cases.py "$seed" "${CASES:-10750}" >"$work/input"
    taskset -c "$cpu" "$work/reference" <"$work/input" >"$work/cpp"
    taskset -c "$cpu" "${CARGO_TARGET_DIR:-target}/release/examples/print_validate_replay" <"$work/input" >"$work/rust"
    cmp "$work/cpp" "$work/rust"
    test "$(wc -l <"$work/rust")" = "$(wc -l <"$work/input")"
    wc -l "$work/rust"
done
