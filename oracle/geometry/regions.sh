#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/regions.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/regions.cpp "$work/reference"
python3 oracle/geometry/regions.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-config --example regions <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") regions"
