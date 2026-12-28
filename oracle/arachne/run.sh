#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-arachne.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/arachne/main.cpp "$work/ref"
cargo build -j4 --release -p orca-geometry --example medial_replay
python3 oracle/arachne/cases.py "${1:-3000}" >"$work/in"
time "$work/ref" <"$work/in" >"$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/medial_replay" <"$work/in" >"$work/rust"
cmp "$work/out" "$work/rust"
wc -l "$work/rust"
oracle/reference_program.sh oracle/arachne/beading.cpp "$work/bead"
cargo build -j4 --release -p orca-arachne --example beading_replay
python3 oracle/arachne/beading.py 50000 >"$work/in"
time "$work/bead" <"$work/in" >"$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/beading_replay" <"$work/in" >"$work/rust"
cmp "$work/out" "$work/rust"
wc -l "$work/rust"
oracle/reference_program.sh oracle/arachne/lines.cpp "$work/lines"
cargo build -j4 --release -p orca-arachne --example lines_replay
python3 oracle/arachne/lines.py 5000 >"$work/in"
time "$work/lines" <"$work/in" >"$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/lines_replay" <"$work/in" >"$work/rust"
cmp "$work/out" "$work/rust"
wc -l "$work/rust"
oracle/reference_program.sh oracle/arachne/graph.cpp "$work/graph"
cargo build -j4 --release -p orca-arachne --example graph_replay
python3 oracle/arachne/cases.py "${1:-3000}" | awk '{$1=500000+(NR%4)*250000;$2=350+NR%3*250;print}' >"$work/in"
time "$work/graph" <"$work/in" >"$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/graph_replay" <"$work/in" >"$work/rust"
cmp "$work/out" "$work/rust"
wc -l "$work/rust"
time "$work/graph" transitions <"$work/in" >"$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/graph_replay" transitions <"$work/in" >"$work/rust"
cmp "$work/out" "$work/rust"
wc -l "$work/rust"
time "$work/graph" transitions segments <"$work/in" >"$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/graph_replay" transitions segments <"$work/in" >"$work/rust"
cmp "$work/out" "$work/rust"
wc -l "$work/rust"
