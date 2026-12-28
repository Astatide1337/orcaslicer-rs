#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/models.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/model/main.cpp "$work/reference"
python3 oracle/model/cases.py >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
cargo run --release -p orca-model --example model_replay <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") models"
# Face detection in ModelObject::split dominates this comparison.
split -l 500 "$work/input" "$work/part"
pids=()
for part in "$work"/part??; do
    "$work/reference" edit <"$part" >"$part.out" &
    pids+=("$!")
done
for pid in "${pids[@]}"; do wait "$pid"; done
cat "$work"/part??.out >"$work/expected"
cargo run --release -p orca-model --example model_replay -- edit <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "cmp passed for $(wc -l <"$work/input") split and conversion cases"
