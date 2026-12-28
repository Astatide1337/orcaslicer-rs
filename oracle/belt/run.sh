#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/belt.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
oracle/reference_program.sh oracle/belt/main.cpp "$work/reference"
cargo build -q -j3 --release -p orca-slices --example belt_replay
ulimit -v 4000000
python3 oracle/belt/cases.py "${1:-912}" 5000 >"$work/input"
time "$work/reference" <"$work/input" >"$work/cpp"
time "${CARGO_TARGET_DIR:-target}/release/examples/belt_replay" <"$work/input" >"$work/rust"
cmp "$work/cpp" "$work/rust"
echo "$(wc -l <"$work/input") identical"
