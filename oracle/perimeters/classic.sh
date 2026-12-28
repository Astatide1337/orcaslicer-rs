#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-perimeters.XXXXXXXX")
trap 'rm -r "$work"' EXIT
source_file="${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}/src/libslic3r/Feature/FuzzySkin/FuzzySkin.cpp"
# Change only the seed in a temporary translation unit, keeping the original source read-only.
sed -e 's@#include "FuzzySkin.hpp"@#include "libslic3r/Feature/FuzzySkin/FuzzySkin.hpp"@' \
    -e 's/thread_local std::mt19937 gen(.*);/thread_local std::mt19937 gen(42);/' "$source_file" > "$work/main.cpp"
cat oracle/perimeters/classic.cpp >> "$work/main.cpp"
oracle/reference_program.sh "$work/main.cpp" "$work/ref"
cargo build --release -j3 -p orca-perimeters --example classic_replay
python3 oracle/perimeters/classic.py "${1:-42}" "${2:-3000}" > "$work/in"
ulimit -v 2097152
time "$work/ref" < "$work/in" > "$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/classic_replay" < "$work/in" > "$work/rs"
cmp "$work/out" "$work/rs"
time "$work/ref" arachne < "$work/in" > "$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/classic_replay" arachne < "$work/in" > "$work/rs"
cmp "$work/out" "$work/rs"

# A single worker consumes the seeded stream in surface order, including split islands.
awk '{print $0,1+NR%4,NR%6,int(NR/5)%4}' "$work/in" > "$work/painted"
for mode in classic arachne; do
    time "$work/ref" "$mode" fuzzy < "$work/painted" > "$work/out"
    time "${CARGO_TARGET_DIR:-target}/release/examples/classic_replay" "$mode" < "$work/painted" > "$work/rs"
    cmp "$work/out" "$work/rs"
done
