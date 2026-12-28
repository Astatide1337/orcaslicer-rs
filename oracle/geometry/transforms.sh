#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/transforms.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/transforms.cpp "$work/reference"
python3 oracle/geometry/transforms.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-geometry --example transforms <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") transforms"
