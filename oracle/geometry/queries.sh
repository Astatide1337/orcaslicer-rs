#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/queries.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/queries.cpp "$work/reference"
python3 oracle/geometry/queries.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-mesh --example queries <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") queries"
