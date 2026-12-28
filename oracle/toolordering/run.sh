#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/toolordering
oracle/reference_program.sh oracle/toolordering/main.cpp "$work/reference"
cargo build --release --example toolordering_replay
ulimit -v 4000000
python3 oracle/toolordering/cases.py "${1:-316}" "${CASES:-3000}" >"$work/input"
time "$work/reference" <"$work/input" >"$work/reference.txt"
time "${CARGO_TARGET_DIR:-target}/release/examples/toolordering_replay" <"$work/input" >"$work/rust.txt"
cmp "$work/reference.txt" "$work/rust.txt"
wc -l "$work/rust.txt"
