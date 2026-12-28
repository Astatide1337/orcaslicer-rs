#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/elephant.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
oracle/reference_program.sh oracle/elephant/main.cpp "$work/reference"
cargo build -q -j3 --release -p orca-slices --example elephant_replay
ulimit -v 4000000
python3 oracle/elephant/cases.py "${1:-317}" 5000 >"$work/input"
time "$work/reference" <"$work/input" >"$work/cpp"
time "${CARGO_TARGET_DIR:-target}/release/examples/elephant_replay" <"$work/input" >"$work/rust"
cmp "$work/cpp" "$work/rust"
echo "$(wc -l <"$work/input") identical"
