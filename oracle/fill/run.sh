#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-fill.XXXXXXXX")
trap 'rm -r "$work"' EXIT
oracle/reference_program.sh oracle/fill/main.cpp "$work/reference"
cargo build --release -j4 -q -p orca-fill --example fill_replay
python3 oracle/fill/cases.py "${1:-42}" 3000 > "$work/input"
time "$work/reference" < "$work/input" > "$work/cpp"
time "${CARGO_TARGET_DIR:-target}/release/examples/fill_replay" < "$work/input" > "$work/rust"
cmp "$work/cpp" "$work/rust"
wc -l "$work/cpp"
