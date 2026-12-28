#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/toolorder
oracle/reference_program.sh oracle/toolorder/main.cpp "$work/reference"
cargo build --release --example toolorder_replay
ulimit -v 4000000
python3 oracle/toolorder/cases.py "${1:-316}" "${CASES:-1000}" >"$work/input"
time "$work/reference" <"$work/input" >"$work/reference.txt"
time "${CARGO_TARGET_DIR:-target}/release/examples/toolorder_replay" <"$work/input" >"$work/rust.txt"
cmp "$work/reference.txt" "$work/rust.txt"
wc -l "$work/rust.txt"
