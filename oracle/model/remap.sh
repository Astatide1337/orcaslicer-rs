#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/remap.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/model/remap.cpp "$work/reference"
python3 oracle/model/remap.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-model --example remap <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") remap"
