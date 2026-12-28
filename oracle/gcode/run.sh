#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/gcode
oracle/reference_program.sh oracle/gcode/main.cpp "$work/reference"
oracle/reference_program.sh oracle/gcode/writer.cpp "$work/writer"
cargo build -q -p orca-gcode --examples
if [[ ${1:-} == generate ]]; then
    python3 oracle/gcode/writer.py 35 2 >oracle/gcode/writer.txt
    "$work/writer" <oracle/gcode/writer.txt >oracle/gcode/writer.gcode
    python3 oracle/gcode/cases.py 64 >oracle/gcode/input.txt
    "$work/reference" <oracle/gcode/input.txt >oracle/gcode/output.txt
fi
ulimit -v 1048576
python3 oracle/gcode/cases.py 10000 >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
"${CARGO_TARGET_DIR:-target}/debug/examples/gcode_replay" <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
wc -l "$work/actual"
python3 oracle/gcode/writer.py 500 16 >"$work/calls"
"$work/writer" <"$work/calls" >"$work/cpp.gcode"
"${CARGO_TARGET_DIR:-target}/debug/examples/writer_replay" <"$work/calls" >"$work/rust.gcode"
cmp "$work/cpp.gcode" "$work/rust.gcode"
wc -c "$work/rust.gcode"
