#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/circles.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/circles.cpp "$work/reference"
python3 oracle/geometry/circles.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-geometry --example circles <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") circles"
