#!/usr/bin/env bash
# Compares crates/geometry/src/clip.rs with ClipperUtils.cpp on seeded shapes.
#   run.sh [first seed]     compare
#   run.sh generate         also store the fixtures of cargo test
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/clip
oracle/reference_program.sh oracle/clip/main.cpp "$work/reference"
cargo build -q --release -p orca-geometry --example clip_replay
replay=${CARGO_TARGET_DIR:-target}/release/examples/clip_replay
if [[ ${1:-} == generate ]]; then
    python3 oracle/clip/cases.py 0 320 | awk 'length < 6000' >crates/geometry/tests/clip_requests.txt
    "$work/reference" <crates/geometry/tests/clip_requests.txt >crates/geometry/tests/clip_answers.txt
    shift
fi
first=${1:-1}
compare() {
    set -e
    python3 oracle/clip/cases.py "$2" 6400 >"$1/$3.in"
    "$1/reference" <"$1/$3.in" >"$1/$3.cpp"
    "$4" <"$1/$3.in" >"$1/$3.rust"
    cmp "$1/$3.cpp" "$1/$3.rust"
}
export -f compare
seq 0 7 | xargs -P6 -I{} bash -c 'compare "$0" $(($1 + {})) {} "$2"' "$work" "$first" "$replay" && status=0 || status=1
echo "$(cat "$work"/[0-7].cpp | wc -l) requests, status $status"
exit $status
