#!/usr/bin/env bash
# Compares crates/slicer/src/print with the reference: run.sh [seed]
#   STEPS=1 run.sh [seed] go on with the walls and the surfaces for the infill
#   run.sh generate [seed]   also store the first cases for cargo test
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/print
mkdir -p "$work/source"
rm -f "${work:?}"/{in,cpp,rust,part}.*
fuzzy=${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}/src/libslic3r/Feature/FuzzySkin/FuzzySkin.cpp
{
    cat oracle/print/main.cpp
    sed -e 's@#include "FuzzySkin.hpp"@#include "libslic3r/Feature/FuzzySkin/FuzzySkin.hpp"@' \
        -e 's/thread_local std::mt19937 gen(.*);/std::mt19937 \&gen = fuzzy_generator;/' "$fuzzy"
} >"$work/source/next"
cmp -s "$work/source/next" "$work/source/main.cpp" || cp "$work/source/next" "$work/source/main.cpp"
oracle/reference_program.sh "$work/source/main.cpp" "$work/reference" &
cargo build -q --release -p orca-slicer --example print_steps
wait $!
replay=${CARGO_TARGET_DIR:-target}/release/examples/print_steps
fixtures=
if [[ ${1:-} == generate ]]; then fixtures=1; shift; fi
first=${1:-1}
compare() {
    set -e
    ulimit -v 4000000
    python3 oracle/print/cases.py "$1" "${CASES:-500}" ${STEPS:+steps} >"$2/in.$1"
    # The reference reads past its list of volumes for some modifiers without slices, see docs/DECISIONS.md.
    # Such a request is left out when the reference crashes on it.
    : >"$2/cpp.$1"
    until "$2/reference" < <(tail -n +$(($(wc -l <"$2/cpp.$1") + 1)) "$2/in.$1") >"$2/part.$1"; do
        cat "$2/part.$1" >>"$2/cpp.$1"
        crashed=$(($(wc -l <"$2/cpp.$1") + 1))
        echo "the reference crashed on request $1:$crashed" >&2
        sed -i "${crashed}d" "$2/in.$1"
    done
    cat "$2/part.$1" >>"$2/cpp.$1"
    RAYON_NUM_THREADS=1 "$3" <"$2/in.$1" >"$2/rust.$1"
    cmp "$2/cpp.$1" "$2/rust.$1"
}
export -f compare
seq "$first" $((first + 7)) | xargs -P8 -I{} bash -c 'compare {} "$0" "$1"' "$work" "$replay" && status=0 || status=1
echo "$(cat "$work"/cpp.* | wc -l) requests, status $status"
if [[ -n $fixtures ]]; then
    paste -d'\n' "$work/in.$first" "$work/cpp.$first" | awk '/^{/ {request = $0; next} length($0) + length(request) < 12000 && n++ < 40 {print request; print}' >crates/slicer/tests/print${STEPS:+_steps}.txt
fi
exit $status
