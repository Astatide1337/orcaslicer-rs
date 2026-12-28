#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/arcs.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/arcs.cpp "$work/reference"
python3 oracle/geometry/arcs.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-geometry --example arcs <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") arcs"
