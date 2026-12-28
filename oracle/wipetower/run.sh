#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/wipetower
oracle/reference_program.sh oracle/wipetower/main.cpp "$work/reference"
cargo build --release --example wipetower_replay
ulimit -v 4000000
python3 oracle/wipetower/cases.py "${1:-316}" "${CASES:-3000}" >"$work/input"
time "$work/reference" <"$work/input" >"$work/reference.txt"
time "${CARGO_TARGET_DIR:-target}/release/examples/wipetower_replay" <"$work/input" >"$work/rust.txt"
cmp "$work/reference.txt" "$work/rust.txt"
wc -l "$work/rust.txt"
for kind in 2 1; do
    python3 oracle/wipetower/whole.py "${1:-316}" "${CASES:-3000}" "$kind" >"$work/whole"
    echo "Whole Type$kind towers"
    time "$work/reference" <"$work/whole" >"$work/reference.txt"
    time "${CARGO_TARGET_DIR:-target}/release/examples/wipetower_replay" <"$work/whole" >"$work/rust.txt"
    cmp "$work/reference.txt" "$work/rust.txt"
    wc -l "$work/rust.txt"
done
