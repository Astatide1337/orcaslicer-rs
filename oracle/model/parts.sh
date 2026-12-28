#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/models.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/model/parts.cpp "$work/reference"
python3 oracle/model/parts.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-model --example parts <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") models"
