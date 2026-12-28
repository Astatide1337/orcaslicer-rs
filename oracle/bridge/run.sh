#!/usr/bin/env bash
set -euo pipefail
export RAYON_NUM_THREADS=${RAYON_NUM_THREADS:-3}
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-bridge.XXXXXXXX")
trap 'rm -r "$work"' EXIT
oracle/reference_program.sh oracle/bridge/main.cpp "$work/ref"
cargo build --release -j3 -p orca-perimeters --example bridge_replay
python3 oracle/bridge/cases.py "${1:-42}" "${2:-3000}" > "$work/in"
ulimit -v 2097152
time "$work/ref" < "$work/in" > "$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/bridge_replay" < "$work/in" > "$work/rs"
cmp "$work/out" "$work/rs"
