#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/painting.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
oracle/reference_program.sh oracle/painting/main.cpp "$work/reference"
cargo build -q -j3 --release -p orca-slices --example painting_replay
export RAYON_NUM_THREADS=3
ulimit -v 4000000
python3 oracle/painting/cases.py "${1:-912}" 1200 >"$work/input"
time "$work/reference" <"$work/input" >"$work/cpp"
time "${CARGO_TARGET_DIR:-target}/release/examples/painting_replay" <"$work/input" >"$work/rust"
cmp "$work/cpp" "$work/rust"
echo "$(wc -l <"$work/input") identical"
