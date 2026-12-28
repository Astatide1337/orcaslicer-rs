#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-fill.XXXXXXXX")
trap 'rm -r "$work"' EXIT
oracle/reference_program.sh oracle/fill/main.cpp "$work/reference"
cargo build --release -j4 -q -p orca-fill --example fill_replay
for pattern in 0 1 2 3 4 5 6; do
    python3 oracle/fill/cases.py "${1:-42}" 3000 "$pattern" > "$work/input"
    echo "pattern $pattern (0 concentric, 1 unanchored honeycomb, 2 line, 3 unanchored TPMS D, 4 cross hatch, 5 3D honeycomb, 6 analytic gyroid)"
    time "$work/reference" < "$work/input" > "$work/cpp"
    time "${CARGO_TARGET_DIR:-target}/release/examples/fill_replay" < "$work/input" > "$work/rust"
    test "$(wc -l < "$work/cpp")" -eq 3000
    cmp "$work/cpp" "$work/rust"
done
