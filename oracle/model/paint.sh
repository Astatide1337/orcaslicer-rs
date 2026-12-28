#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/paint.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/model/paint.cpp "$work/reference"
python3 oracle/model/paint.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-model --example paint <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") paint"
