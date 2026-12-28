#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${TMPDIR:-/tmp}/agent-plates
mkdir -p "$work"
seed=${1:-54109}
src=${ORCA_REFERENCE_SOURCE:-"$HOME/.local/share/orcaslicer-rs/reference"}/src
python3 oracle/plates/extract.py "$src" >"$work/tower.new"
cmp -s "$work/tower.new" "$work/tower.cpp" || mv "$work/tower.new" "$work/tower.cpp"
oracle/reference_program.sh oracle/plates/main.cpp "$work/ref"
oracle/reference_program.sh "$work/tower.cpp" "$work/tower"
cargo build -j3 --release --example plates_replay
ulimit -v 4000000
replay=${CARGO_TARGET_DIR:-target}/release/examples/plates_replay
python3 oracle/plates/generate.py "$seed" 12000 >"$work/in"
"$work/ref" <"$work/in" >"$work/out"
"$replay" <"$work/in" >"$work/rust"
cmp "$work/out" "$work/rust"
python3 oracle/plates/towers.py "$((seed+1))" 6000 >"$work/tin"
"$work/tower" <"$work/tin" >"$work/tout"
"$replay" tower <"$work/tin" >"$work/trust"
cmp "$work/tout" "$work/trust"
wc -l "$work/rust" "$work/trust"
