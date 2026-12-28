#!/usr/bin/env bash
set -euo pipefail
export RAYON_NUM_THREADS=${RAYON_NUM_THREADS:-3}
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-perimeters.XXXXXXXX")
trap 'rm -r "$work"' EXIT
source_file="${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}/src/libslic3r/Feature/FuzzySkin/FuzzySkin.cpp"
# Change only the seed in a temporary translation unit, keeping the original source read-only.
sed -e 's@#include "FuzzySkin.hpp"@#include "libslic3r/Feature/FuzzySkin/FuzzySkin.hpp"@' \
    -e 's/thread_local std::mt19937 gen(.*);/thread_local std::mt19937 gen(42);/' "$source_file" > "$work/main.cpp"
cat oracle/perimeters/classic.cpp >> "$work/main.cpp"
reference=${ORCA_PERIMETERS_REFERENCE:-"$work/ref"}
if [[ -z ${ORCA_PERIMETERS_REFERENCE:-} ]]; then
    oracle/reference_program.sh "$work/main.cpp" "$reference"
fi
cargo build --release -j3 -p orca-perimeters --example classic_replay
python3 oracle/perimeters/classic.py "${1:-42}" "${2:-3000}" > "$work/in"
ulimit -v 2097152
compare() {
    local input=$1 mode=$2
    shift 2
    TIMEFORMAT='%3R'
    { time "$reference" "$mode" "$@" < "$work/$input" > "$work/out"; } 2>"$work/cpp.time" || { cat "$work/cpp.time"; return 1; }
    { time "${CARGO_TARGET_DIR:-target}/release/examples/classic_replay" "$mode" < "$work/$input" > "$work/rs"; } 2>"$work/rs.time" || { cat "$work/rs.time"; return 1; }
    test "$(wc -l < "$work/out")" -eq "$count"
    cmp "$work/out" "$work/rs"
    printf '%s %s %s matched, C++ %ss, Rust %ss\n' "$mode" "$input" "$count" "$(cat "$work/cpp.time")" "$(cat "$work/rs.time")"
}
count=${2:-3000}
# A single TBB worker consumes the seeded stream in surface order, including split islands.
awk '{print $0,1+NR%4,NR%6,int(NR/5)%4}' "$work/in" > "$work/painted"
python3 oracle/perimeters/classic.py "${1:-42}" "$count" extra > "$work/settings"
for mode in classic arachne; do
    compare in "$mode"
    compare painted "$mode" fuzzy
    compare settings "$mode"
done
