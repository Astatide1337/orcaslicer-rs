#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-fill.XXXXXXXX")
trap 'rm -r "$work"' EXIT
export reference=${ORCA_FILL_REFERENCE:-"$work/reference"}
if [[ -z ${ORCA_FILL_REFERENCE:-} ]]; then
    oracle/reference_program.sh oracle/fill/main.cpp "$reference"
fi
export count=${ORCA_FILL_CASES:-3000}
cargo build --release -j4 -q -p orca-fill --example fill_replay
export work
export replay="${CARGO_TARGET_DIR:-target}/release/examples/fill_replay"
export seed=${1:-42}
compare() {
    set -e
    local base="$work/$1"
    python3 oracle/fill/cases.py "$seed" "$count" "$1" > "$base.in"
    TIMEFORMAT='%3R'
    { time "$reference" "$base.walls" < "$base.in" > "$base.cpp"; } 2>"$base.cpp.time" || { cat "$base.cpp.time"; return 1; }
    if (( $1 >= 35 )); then
        paste "$base.in" "$base.walls" > "$base.replay"
        mv "$base.replay" "$base.in"
    fi
    { time "$replay" < "$base.in" > "$base.rs"; } 2>"$base.rs.time" || { cat "$base.rs.time"; return 1; }
    test "$(wc -l < "$base.cpp")" -eq "$count"
    cmp "$base.cpp" "$base.rs"
    printf '%s %s matched, C++ %ss, Rust %ss\n' "$2" "$count" "$(cat "$base.cpp.time")" "$(cat "$base.rs.time")"
}
export -f compare
# Wall and gap timings include C++ dependency generation and capture.
# Start the slowest comparisons first to keep all four workers occupied.
printf '%s\n' '27 AdaptiveD' '29 AdaptiveFK' '3 TPMS-D' '28 AdaptiveGyroid' \
    '8 Octagram' '9 Archimedean' '24 FischerKoch' '25 OptimizedGyroid' '7 Hilbert' '38 GapFill' \
    '14 Cubic' '13 Stars' '1 Honeycomb' '6 Gyroid' '5 Honeycomb3D' '12 Triangles' '32 SupportCubic' \
    '11 Grid' '4 CrossHatch' '31 AdaptiveCubic' '2 Line' '15 QuarterCubic' '16 LateralHoneycomb' \
    '17 LateralLattice' '0 Concentric' '36 ConcentricInternal' '30 Lightning' '35 ConcentricWalls' \
    '37 SpiralWalls' '33 LockedZag' '18 Rectilinear' '19 AlignedRectilinear' '26 SupportBase' \
    '21 MonotonicLines' '20 Monotonic' '10 SpiralInset' '22 ZigZag' '23 CrossZag' '34 VariableWidth' |
    xargs -P4 -n2 bash -c 'compare "$1" "$2"' _
