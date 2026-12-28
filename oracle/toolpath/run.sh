#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-toolpath.XXXXXXXX")
trap 'rm -r "$work"' EXIT
oracle/reference_program.sh oracle/toolpath/main.cpp "$work/reference"
cargo build -j4 -q -p orca-toolpath --example toolpath_replay
python3 oracle/toolpath/cases.py "${1:-42}" 6000 > "$work/input"
"$work/reference" < "$work/input" > "$work/cpp"
"${CARGO_TARGET_DIR:-target}/debug/examples/toolpath_replay" < "$work/input" > "$work/rust"
cmp "$work/cpp" "$work/rust"
wc -l "$work/cpp"
oracle/reference_program.sh oracle/toolpath/seam.cpp "$work/seam"
cargo build -j4 -q -p orca-toolpath --example seam_replay
python3 oracle/toolpath/seam.py "${1:-42}" 3000 > "$work/input"
"$work/seam" < "$work/input" > "$work/cpp"
"${CARGO_TARGET_DIR:-target}/debug/examples/seam_replay" < "$work/input" > "$work/rust"
cmp "$work/cpp" "$work/rust"
wc -l "$work/cpp"
