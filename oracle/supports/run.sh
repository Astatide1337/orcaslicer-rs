#!/usr/bin/env bash
# Compare intermediate layers and the public generators on real models.
set -euo pipefail
cd "$(dirname "$0")/../.."
ulimit -v 4000000
export CARGO_BUILD_JOBS=2 RAYON_NUM_THREADS=1
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/supports
mkdir -p "$work"
# The two detection helpers are private to SupportMaterial.cpp.
source_file=${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}/src/libslic3r/Support/SupportMaterial.cpp
{
    sed '/^\/\/ Detection helpers/,$d' oracle/supports/main.cpp
    echo 'namespace Slic3r {'
    sed -n '72,74p;89,100p;1205,1251p;1294,1376p;1405,1766p;1770s/$/;/p;1814,1916p;2024,2065p' "$source_file"
    echo '}'
    sed -n '/^\/\/ Detection helpers/,$p' oracle/supports/main.cpp
} >"$work/next"
cmp -s "$work/next" "$work/main.cpp" || cp "$work/next" "$work/main.cpp"
oracle/reference_program.sh "$work/main.cpp" "$work/reference"
cargo build -q --release -p orca-supports --example supports_replay
seed=${1:-1}
count=${CASES:-1000}
python3 oracle/supports/cases.py "$seed" "$count" ${TREE_GENERATION:+"$TREE_GENERATION"} >"$work/requests"
"$work/reference" <"$work/requests" | awk '/^Error: (Not precalculated |Potentially lost branch!, critical: )/ { print > "/dev/stderr"; next } { print }' >"$work/pairs"
test "$(wc -l <"$work/pairs")" -eq "$((2 * count))"
sed -n '2~2p' "$work/pairs" >"$work/expected"
sed -n '1~2p' "$work/pairs" | "${CARGO_TARGET_DIR:-target}/release/examples/supports_replay" >"$work/actual"
cmp "$work/expected" "$work/actual"
echo "seed $seed, $count identical requests"
