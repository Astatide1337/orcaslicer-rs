#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
ref=${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}
prefix=${ORCA_DEPS:-$ref/../refbuild/deps/build/OrcaSlicer_dep/usr/local}
lib=$ref/src/libslic3r
oracle=$root/oracle/mesh
work=$(mktemp -d "${TMPDIR:-/tmp}/mesh.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
touch libslic3r_version.h
flags=(-std=c++17 -O1 -DNDEBUG -ffunction-sections -fdata-sections -I. -I"$prefix/include" -I"$prefix/include/eigen3" -I"$ref/src" -I"$lib" -I"$ref/deps_src" -I"$ref/deps_src/libigl")
g++ "${flags[@]}" -c "$lib/TriangleMesh.cpp" &
pid=$!
g++ "${flags[@]}" -c "$ref/deps_src/admesh/util.cpp"
wait "$pid"
g++ "${flags[@]}" "$oracle/main.cpp" ./*.o -L"$prefix/lib" -Wl,--gc-sections -ltbb -ltbbmalloc -ldl -pthread -o reference
python3 "$oracle/cases.py" "$ref" >input
./reference <input >expected
cargo run --manifest-path "$root/Cargo.toml" -j6 --release -p orca-mesh --example mesh_replay <input >actual
cmp expected actual
echo "cmp passed for $(wc -l <input) indexed meshes"
if [[ ${1:-} == --fixtures ]]; then
    sed -n '1,24p;2004p' input >"$oracle/cases.txt"
    ./reference <"$oracle/cases.txt" >"$oracle/expected.txt"
fi
