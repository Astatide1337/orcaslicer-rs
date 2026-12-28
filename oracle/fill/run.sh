#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-fill.XXXXXXXX")
trap 'rm -r "$work"' EXIT
oracle/reference_program.sh oracle/fill/main.cpp "$work/reference"
cargo build --release -j4 -q -p orca-fill --example fill_replay
export work
export replay="${CARGO_TARGET_DIR:-target}/release/examples/fill_replay"
export seed=${1:-42}
compare() {
    set -e
    local base="$work/$1"
    python3 oracle/fill/cases.py "$seed" 3000 "$1" > "$base.in"
    TIMEFORMAT='%3R'
    { time "$work/reference" < "$base.in" > "$base.cpp"; } 2>"$base.cpp.time" || { cat "$base.cpp.time"; return 1; }
    { time "$replay" < "$base.in" > "$base.rs"; } 2>"$base.rs.time" || { cat "$base.rs.time"; return 1; }
    test "$(wc -l < "$base.cpp")" -eq 3000
    cmp "$base.cpp" "$base.rs"
    printf '%s 3000 matched, C++ %ss, Rust %ss\n' "$2" "$(cat "$base.cpp.time")" "$(cat "$base.rs.time")"
}
export -f compare
# Longest comparisons start first.
printf '%s\n' '27 AdaptiveD' '28 AdaptiveGyroid' '29 AdaptiveFK' | xargs -P3 -n2 bash -c 'compare "$1" "$2"' _
printf '%s\n' '3 TPMS-D' '9 Archimedean' '8 Octagram' '7 Hilbert' '1 Honeycomb' '6 Gyroid' \
    '4 CrossHatch' '5 Honeycomb3D' '2 Line' '0 Concentric' '10 SpiralInset' '11 Grid' '12 Triangles' '13 Stars' '14 Cubic' \
    '15 QuarterCubic' '16 LateralHoneycomb' '17 LateralLattice' '18 Rectilinear' '19 AlignedRectilinear' '22 ZigZag' '23 CrossZag' '20 Monotonic' '21 MonotonicLines' '24 FischerKoch' '25 OptimizedGyroid' '26 SupportBase' '30 Lightning' '31 AdaptiveCubic' '32 SupportCubic' |
    xargs -P4 -n2 bash -c 'compare "$1" "$2"' _
