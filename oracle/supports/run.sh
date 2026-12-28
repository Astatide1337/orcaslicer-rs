#!/usr/bin/env bash
# Compare support layer operations on real slices and upstream contacts.
set -euo pipefail
cd "$(dirname "$0")/../.."
ulimit -v 4000000
export CARGO_BUILD_JOBS=2 RAYON_NUM_THREADS=1
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/supports
mkdir -p "$work"
oracle/reference_program.sh oracle/supports/main.cpp "$work/reference"
cargo build -q --release -p orca-supports --example supports_replay
seed=${1:-1}
count=${CASES:-1000}
python3 oracle/supports/cases.py "$seed" "$count" >"$work/requests"
"$work/reference" <"$work/requests" >"$work/pairs"
test "$(wc -l <"$work/pairs")" -eq "$((2 * count))"
sed -n '2~2p' "$work/pairs" >"$work/expected"
sed -n '1~2p' "$work/pairs" | "${CARGO_TARGET_DIR:-target}/release/examples/supports_replay" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "seed $seed, $count identical requests"
