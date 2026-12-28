#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/boxes.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/boxes.cpp "$work/reference"
python3 oracle/geometry/boxes.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-geometry --example boxes <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") boxes"
