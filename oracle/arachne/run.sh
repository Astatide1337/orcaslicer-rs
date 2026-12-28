#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-arachne.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
export RAYON_NUM_THREADS=${RAYON_NUM_THREADS:-4}
oracle/reference_program.sh oracle/arachne/main.cpp "$work/ref"
cargo build -j4 --release -p orca-geometry -p orca-arachne \
    --example medial_replay --example beading_replay --example lines_replay \
    --example graph_replay --example walls_replay

compare() {
    local mode=$1 input=$2
    shift 2
    echo "$mode $* — C++ then Rust"
    time "$work/ref" "$mode" "$@" <"$input" >"$work/out"
    time "${CARGO_TARGET_DIR:-target}/release/examples/${mode}_replay" "$@" <"$input" >"$work/rust"
    cmp "$work/out" "$work/rust"
    wc -l "$work/rust"
}

python3 oracle/arachne/cases.py "${1:-3000}" >"$work/rings"
compare medial "$work/rings"
python3 oracle/arachne/beading.py 50000 >"$work/beads"
compare beading "$work/beads"
python3 oracle/arachne/lines.py 5000 >"$work/lines"
compare lines "$work/lines"
awk '{$1=500000+(NR%4)*250000;$2=350+NR%3*250;print}' "$work/rings" >"$work/graph"
compare graph "$work/graph"
compare graph "$work/graph" transitions
compare graph "$work/graph" transitions segments
python3 oracle/arachne/walls.py <"$work/rings" >"$work/walls"
compare walls "$work/walls"
