#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
oracle=$root/oracle/chain
ref=${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}
lib=$ref/src/libslic3r
prefix=${ORCA_DEPS:-$ref/../refbuild/deps/build/OrcaSlicer_dep/usr/local}
work=$(mktemp -d "${TMPDIR:-/tmp}/chain.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
touch libslic3r_version.h
flags=(-std=c++17 -O2 -DNDEBUG -ffunction-sections -fdata-sections -I. -I"$ref/src" -I"$lib"
       -I"$ref/deps_src" -I"$ref/deps_src/libigl" -I"$prefix/include/eigen3" -I"$prefix/include" -I"$prefix/include/occt")
running=0
for src in "$oracle/main.cpp" "$lib/GCode/OrderingStrategies.cpp" "$lib"/{ExPolygon,Polygon,Polyline,MultiPoint,Point,Circle,BoundingBox,libslic3r}.cpp; do
    g++ "${flags[@]}" -c "$src" &
    running=$((running+1))
    if (( running == 5 )); then wait -n; running=4; fi
done
while (( running )); do wait -n; running=$((running-1)); done
g++ "${flags[@]}" ./*.o "$oracle/quarantine.cpp" -Wl,--gc-sections,--wrap=_ZdlPvm "$prefix/lib/libtbbmalloc.a" -ldl -pthread -o reference
python3 "$oracle/cases.py" >input
./reference <input >expected
cargo build --manifest-path "$root/Cargo.toml" -j5 --release -p orca-geometry --example chain_replay
rust=${CARGO_TARGET_DIR:-$root/target}/release/examples/chain_replay
"$rust" <input >actual
cmp expected actual
echo "cmp passed for $(wc -l <input) cases"
if [[ ${1:-} == --fixtures ]]; then
    awk 'NR<=90 || (NR>90 && NR<=450 && $2<=16) || (NR>21600 && NR<=21650 && $2<=24)' input >"$oracle/cases.txt"
    ./reference <"$oracle/cases.txt" >"$oracle/expected.txt"
elif [[ ${1:-} == --bench ]]; then
    for op in g r; do
        python3 "$oracle/cases.py" "$op" >input
        echo "$op, five 3000-segment cases, C++ then Rust"
        time ./reference <input >expected
        time "$rust" <input >actual
        cmp expected actual
    done
fi
