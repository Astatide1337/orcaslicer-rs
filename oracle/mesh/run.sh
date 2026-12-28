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
g++ "${flags[@]}" -c "$lib/Geometry/ConvexHull.cpp" "$lib/Polygon.cpp"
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
g++ "${flags[@]}" -c "$lib/LocalesUtils.cpp"
admesh=${ORCA_ADMESH:-$ref/../refbuild/build/deps_src/admesh/Release/libadmesh.a}
libs=(-L"$prefix/lib" -Wl,--gc-sections -Wl,--start-group -ltbb -ltbbmalloc -lboost_log -lboost_thread -lboost_filesystem -lboost_atomic -lboost_nowide -Wl,--end-group -ldl -pthread)
g++ "${flags[@]}" "$oracle/stl.cpp" TriangleMesh.o "$admesh" LocalesUtils.o "${libs[@]}" -o stlref
python3 "$oracle/stl_cases.py" "$ref" >stlin
mkdir stlout stlrs
./stlref stlout <stlin >stlexp
cargo run --manifest-path "$root/Cargo.toml" -j6 --release -p orca-mesh --example stl_replay -- stlrs <stlin >stlactual
cmp stlexp stlactual
for f in stlout/*; do cmp "$f" "stlrs/${f##*/}"; done
echo "cmp passed for $(wc -l <stlin) STL inputs and $(ls -1 stlout | wc -l) exports"
if [[ ${1:-} == --fixtures ]]; then
    # Preserve spaces at the ends of the STL header and footer across text editors.
    python3 -c 'from pathlib import Path;print(Path("stlout/0.ascii").read_bytes().hex())' >"$oracle/0.ascii.hex"
    cp stlout/0.bin "$oracle/"
    sed -n '2p' stlexp >"$oracle/stl.txt"
fi
g++ "${flags[@]}" -I"$prefix/include/occt" -c "$lib/Format/OBJ.cpp" "$lib/Format/objparser.cpp"
g++ "${flags[@]}" "$oracle/obj.cpp" OBJ.o objparser.o TriangleMesh.o "$admesh" LocalesUtils.o "${libs[@]}" -o objref
python3 "$oracle/obj_cases.py" "$ref" >objin
./objref <objin >objexp
cargo run --manifest-path "$root/Cargo.toml" -j6 --release -p orca-mesh --example obj_replay <objin >objactual
cmp objexp objactual
echo "cmp passed for $(wc -l <objin) OBJ inputs"
if [[ ${1:-} == --fixtures ]]; then
    cp model1.obj test.mtl "$oracle/"
    sed -n '2p' objexp >"$oracle/obj.txt"
fi
g++ "${flags[@]}" -c "$lib/TriangleMeshSlicer.cpp"
g++ "${flags[@]}" "$oracle/slice.cpp" TriangleMeshSlicer.o Polygon.o TriangleMesh.o "$admesh" LocalesUtils.o "${libs[@]}" -o sliceref
python3 "$oracle/slice_cases.py" >slicein
./sliceref <slicein >sliceexp
cargo run --manifest-path "$root/Cargo.toml" -j6 --release -p orca-mesh --example slice_replay <slicein >sliceactual
cmp sliceexp sliceactual
echo "cmp passed for $(wc -l <slicein) slice cases ($(awk '{n+=$3} END{print n}' slicein) planes)"
if [[ ${1:-} == --fixtures ]]; then
    sed -n '1,16p;321p;344p' slicein >"$oracle/slices.txt"
    ./sliceref <"$oracle/slices.txt" >"$oracle/polygons.txt"
fi
./sliceref slabs <slicein >slabexp
cargo run --manifest-path "$root/Cargo.toml" -j6 --release -p orca-mesh --example slice_replay -- slabs <slicein >slabactual
cmp slabexp slabactual
echo "cmp passed for $(wc -l <slicein) slab cases"
if [[ ${1:-} == --fixtures ]]; then
    ./sliceref slabs <"$oracle/slices.txt" >"$oracle/slabs.txt"
fi
g++ "${flags[@]}" "$oracle/cut.cpp" TriangleMeshSlicer.o Polygon.o TriangleMesh.o "$admesh" LocalesUtils.o "${libs[@]}" -o cutref
./cutref <slicein >cutexp
cargo run --manifest-path "$root/Cargo.toml" -j6 --release -p orca-mesh --example slice_replay -- cut <slicein >cutactual
cmp cutexp cutactual
echo "cmp passed for $(awk '{n+=$3} END{print n}' slicein) uncapped cuts"
if [[ ${1:-} == --fixtures ]]; then
    head -1 cutexp >"$oracle/cut.txt"
fi
