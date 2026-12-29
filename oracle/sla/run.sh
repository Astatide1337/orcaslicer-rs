#!/usr/bin/env bash
# run.sh [seed count] or run.sh generate
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export ORCA_AGENT_TASK=sla
export RAYON_NUM_THREADS=2
oracle/reference_program.sh oracle/sla/main.cpp "$work/reference"
if [[ ${1:-} == generate ]]; then
    python3 oracle/sla/cases.py 735 16 | sed 's/ *$//' >crates/sla/tests/layers.txt
    "$work/reference" <crates/sla/tests/layers.txt >crates/sla/tests/layers.bin
    shift
fi
seed=${1:-735}
count=${2:-1000}
python3 oracle/sla/cases.py "$seed" "$count" >"$work/input"
root=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
for model in "$root"/reference/resources/calib/temperature_tower/*.stl; do
    cargo run -q --release -p orca-sla --example sla_replay -- "$model" >>"$work/input"
done
"$work/reference" <"$work/input" >"$work/first"
for pass in 2 3; do
    "$work/reference" <"$work/input" | cmp "$work/first" -
done
cargo run -q --release -p orca-sla --example sla_replay <"$work/input" | cmp "$work/first" -
echo "$(wc -l <"$work/input") layers, seed $seed: three C++ runs and Rust identical (grayscale and PNG)"
