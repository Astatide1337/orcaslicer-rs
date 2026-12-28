#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
ref=${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}
lib=$ref/src/libslic3r
oracle=$root/oracle/geometry
work=$(mktemp -d "${TMPDIR:-/tmp}/geometry.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
# Optional directory containing extracted upstream archives for offline runs.
deps=${GEOMETRY_DEPS:-$work}
prefix=${ORCA_DEPS:-$ref/../refbuild/deps/build/OrcaSlicer_dep/usr/local}
if [[ -z ${GEOMETRY_DEPS:-} && -f "$prefix/include/eigen3/Eigen/Core" && -f "$prefix/lib/libtbbmalloc.a" ]]; then
    deps=$prefix
fi
if [[ $deps == "$work" ]]; then
    for name in Eigen Boost Cereal; do
        recipe=("$ref/deps/$name/"*.cmake)
        url=$(awk '$1=="URL"{gsub(/"/,"");print $2}' "${recipe[@]}")
        hash=$(awk -F= '/URL_HASH SHA256=/{print $2}' "${recipe[@]}")
        curl -fsSL "$url" -o "$name"
        echo "$hash  $name" | sha256sum -c -
        python3 -c 'import shutil,sys; shutil.unpack_archive(sys.argv[1],".","gztar" if sys.argv[1]=="Boost" else "zip")' "$name"
    done
fi
# No version strings are used by these translation units.
touch libslic3r_version.h
flags=(-std=c++20 -O1 -DNDEBUG -ffunction-sections -fdata-sections -I. -I"$deps/eigen-5.0.1" -I"$deps/cereal-1.3.0/include" -I"$ref/src" -I"$lib" -I"$ref/deps_src" -I"$ref/deps_src/libigl")
for dir in "$deps"/boost-1.84.0/libs/{*,numeric/*}/include; do flags+=("-I$dir"); done
link=(-ltbbmalloc)
if [[ $deps == "$prefix" ]]; then
    flags+=(-I"$deps/include/eigen3" -I"$deps/include")
    link=("$deps/lib/libtbbmalloc.a" -ldl -pthread)
fi
pids=()
for unit in Point Line MultiPoint Polygon Polyline ExPolygon Circle Geometry Geometry/ConvexHull BoundingBox EdgeGrid; do
    g++ "${flags[@]}" -c "$lib/$unit.cpp" &
    pids+=("$!")
    if (( ${#pids[@]} == 6 )); then wait "${pids[0]}"; pids=("${pids[@]:1}"); fi
done
for pid in "${pids[@]}"; do wait "$pid"; done
g++ "${flags[@]}" "$oracle/main.cpp" "$lib/libslic3r.cpp" ./*.o -Wl,--gc-sections "${link[@]}" -o reference
python3 "$oracle/cases.py" "$ref" >input
./reference <input >expected
cargo run --manifest-path "$root/Cargo.toml" -j6 --release -p orca-geometry --example geometry_replay <input >actual
cmp expected actual
echo "cmp passed for $(wc -l <input) cases"
if [[ ${1:-} == --fixtures ]]; then
    { head -128 input; tail -80 input; } >"$oracle/cases.txt"
    ./reference --compact <"$oracle/cases.txt" >"$oracle/expected.txt"
fi
