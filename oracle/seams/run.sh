#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/seams
mkdir -p "$work"
ulimit -v 4000000
oracle/reference_program.sh oracle/seams/main.cpp "$work/reference"
cargo build -q --release -p orca-seams --example seams_replay
python3 oracle/seams/cases.py "${1:-1}" "${CASES:-5000}" >"$work/in"
time "$work/reference" <"$work/in" >"$work/cpp"
export RAYON_NUM_THREADS=1
time "${CARGO_TARGET_DIR:-target}/release/examples/seams_replay" <"$work/in" >"$work/rust"
cmp "$work/cpp" "$work/rust"
wc -l "$work/cpp"
