#!/usr/bin/env bash
# Run from the workspace root. Report every differing line, including signed zero.
set -euo pipefail
reference=${ORCA_REFERENCE:-"$HOME/.local/share/orcaslicer-rs/reference"}
oracle="$HOME/.cache/orcaslicer-rs/arrange/main"
oracle/reference_program.sh oracle/arrange/main.cpp "$oracle"
cargo build --release -j3 -p orca-arrange --example arrange_replay
replay="${CARGO_TARGET_DIR:-target}/release/examples/arrange_replay"
work=$(mktemp -d "${TMPDIR:-/tmp}/arrange.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
ulimit -v 4000000
export RAYON_NUM_THREADS=3
cores=$(python3 -c 'import os; print(",".join(map(str,sorted(os.sched_getaffinity(0))[:3])))')
if (($# == 0)); then set -- 331 977; fi
python3 oracle/arrange/cases.py "$@" >"$work/input"
find "$reference/resources" "$reference/tests/data" -type f \( -iname '*.obj' -o -iname '*.stl' \) |
    LC_ALL=C sort | taskset -c "$cores" "$replay" models >>"$work/input"
for run in 1 2; do
    time taskset -c "$cores" "$oracle" <"$work/input" | grep '^RESULT' >"$work/cpp$run"
done
cmp "$work/cpp1" "$work/cpp2"
time taskset -c "$cores" "$replay" <"$work/input" >"$work/rust"
diff -U0 "$work/cpp1" "$work/rust"
