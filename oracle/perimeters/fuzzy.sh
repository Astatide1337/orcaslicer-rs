#!/usr/bin/env bash
set -euo pipefail
export RAYON_NUM_THREADS=${RAYON_NUM_THREADS:-3}
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/orca-fuzzy.XXXXXXXX")
trap 'rm -r "$work"' EXIT
source_file="${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}/src/libslic3r/Feature/FuzzySkin/FuzzySkin.cpp"
# Change only the seed in a temporary translation unit, keeping the original source read-only.
sed -e 's@#include "FuzzySkin.hpp"@#include "libslic3r/Feature/FuzzySkin/FuzzySkin.hpp"@' \
    -e 's/thread_local std::mt19937 gen(.*);/thread_local std::mt19937 gen(42);/' "$source_file" > "$work/main.cpp"
cat oracle/perimeters/fuzzy.cpp >> "$work/main.cpp"
oracle/reference_program.sh "$work/main.cpp" "$work/ref"
cargo build --release -j3 -p orca-perimeters --example fuzzy_replay
python3 oracle/perimeters/fuzzy.py "${1:-42}" "${2:-2000}" > "$work/in"
ulimit -v 2097152
time "$work/ref" < "$work/in" > "$work/out"
time "${CARGO_TARGET_DIR:-target}/release/examples/fuzzy_replay" < "$work/in" > "$work/rs"
cmp "$work/out" "$work/rs"
