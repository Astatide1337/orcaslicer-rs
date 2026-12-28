#!/usr/bin/env bash
# Compares crates/slicer/src/slicing.rs with the reference: run.sh [seed]
#   run.sh generate [seed]   also store the first cases for cargo test
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/slicing
oracle/reference_program.sh oracle/slicing/main.cpp "$work/reference"
cargo build -q --release -p orca-slicer --example slicing
replay=${CARGO_TARGET_DIR:-target}/release/examples/slicing
fixtures=
if [[ ${1:-} == generate ]]; then fixtures=1; shift; fi
first=${1:-1}
rm -f "${work:?}"/{in,cpp,rust}.*
compare() {
    set -e
    ulimit -v 4000000
    python3 oracle/slicing/cases.py "$1" 5000 >"$2/in.$1"
    "$2/reference" <"$2/in.$1" >"$2/cpp.$1"
    "$3" <"$2/in.$1" >"$2/rust.$1"
    cmp "$2/cpp.$1" "$2/rust.$1"
}
export -f compare
seq "$first" $((first + 3)) | xargs -P4 -I{} bash -c 'compare {} "$0" "$1"' "$work" "$replay" && status=0 || status=1
echo "$(cat "$work"/cpp.* | wc -l) requests, status $status"
if [[ -n $fixtures ]]; then
    paste -d'\n' "$work/in.$first" "$work/cpp.$first" | awk '/^{/ {request = $0; next} length($0) + length(request) < 6000 && n++ < 60 {print request; print}' >crates/slicer/tests/slicing.txt
fi
exit $status
