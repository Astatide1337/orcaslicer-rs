#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export RAYON_NUM_THREADS=3
work=${ORCA_ORACLE_CACHE:-"${TMPDIR:-/tmp}/agent-layer-fills"}/layer_fill
mkdir -p "$work"
oracle/reference_program.sh oracle/layer_fill/main.cpp "$work/reference"
cargo build --release -j3 -q -p orca-slicer --example layer_fill
ulimit -v 4000000
python3 oracle/layer_fill/cases.py "${1:-42}" "${2:-435}" >"$work/in"
time "$work/reference" <"$work/in" >"$work/replay"
cut -f1 "$work/replay" >"$work/state"
cut -f2 "$work/replay" >"$work/cpp"
time "${CARGO_TARGET_DIR:-target}/release/examples/layer_fill" <"$work/state" >"$work/rust"
cmp "$work/cpp" "$work/rust"
echo "$(wc -l <"$work/cpp") identical requests"
