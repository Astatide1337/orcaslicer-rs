#!/usr/bin/env bash
set -euo pipefail
export RAYON_NUM_THREADS=${RAYON_NUM_THREADS:-3}
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-perimeters.XXXXXXXX")
trap 'rm -r "$work"' EXIT
oracle/reference_program.sh oracle/perimeters/main.cpp "$work/ref"
cargo build --release -j3 -p orca-perimeters --example perimeters_replay
python3 oracle/perimeters/cases.py "${1:-42}" "${2:-3000}" > "$work/in"
ulimit -v 2097152
time "$work/ref" < "$work/in" > "$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/perimeters_replay" < "$work/in" > "$work/rs"
cmp "$work/out" "$work/rs"
