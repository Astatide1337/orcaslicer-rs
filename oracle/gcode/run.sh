#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/gcode
oracle/reference_program.sh oracle/gcode/main.cpp "$work/reference"
cargo build -q -p orca-gcode --example gcode_replay
if [[ ${1:-} == generate ]]; then
    python3 oracle/gcode/cases.py 64 >oracle/gcode/input.txt
    "$work/reference" <oracle/gcode/input.txt >oracle/gcode/output.txt
fi
ulimit -v 1048576
python3 oracle/gcode/cases.py 10000 >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
"${CARGO_TARGET_DIR:-target}/debug/examples/gcode_replay" <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
wc -l "$work/actual"
