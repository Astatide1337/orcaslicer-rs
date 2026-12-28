#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/cdt.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/cdt.cpp "$work/reference"
python3 oracle/geometry/cdt.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-geometry --example cdt <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") cdt"
