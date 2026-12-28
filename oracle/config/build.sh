#!/usr/bin/env bash
# Build the definitions and both replay programs from the reference sources.
set -euo pipefail
src=/ref/src/libslic3r deps=/ref/deps_src
bambu=$(sed -n 's/^set(SLIC3R_VERSION "\(.*\)".*/\1/p' /ref/version.inc)
mkdir -p gen
sed 's/@SLIC3R_APP_NAME@/OrcaSlicer/g;s/@SLIC3R_APP_KEY@/OrcaSlicer/g;s/@SLIC3R_VERSION@/'"$bambu"'/g;s/@SoftFever_VERSION@/2.5.5/g;s/@[A-Za-z0-9_]*@/0/g' \
    "$src/libslic3r_version.h.in" >gen/version.new
cmp -s gen/version.new gen/libslic3r_version.h || mv gen/version.new gen/libslic3r_version.h
includes=(-I/ref/src -I"$src" -Igen -isystem /usr/include/eigen3 -I"$deps" -I"$deps/clipper2/Clipper2Lib/include")
for d in "$deps"/*/ "$deps/fast_float/include"; do includes+=(-I"$d"); done
export INCLUDES="${includes[*]}"
compile() {
    local out=$(basename "${1%.*}").o cc="clang++ -std=c++17"
    [[ $1 == *.c ]] && cc=clang
    [[ $out -nt $1 && $out -nt gen/libslic3r_version.h ]] || $cc -O1 -DNDEBUG -w $INCLUDES -c "$1" -o "$out"
}
export -f compile
units=("$src"/{Config,ColorDecomposeRecipe,FilamentMixer,PrintConfig,libslic3r,LocalesUtils,MaterialType,MultiPoint,Platform,Point,Polygon,Semver,Time,utils,GCode/Thumbnails}.cpp
    "$deps"/semver/semver.c "$deps"/miniz/miniz.c)
common=(Config ColorDecomposeRecipe FilamentMixer PrintConfig libslic3r LocalesUtils MaterialType MultiPoint Platform Point Polygon Semver Time utils Thumbnails semver miniz)
printf '%s\n' "${units[@]}" /oracle/{dump_defs,replay,operations,rules}.cpp | xargs -P"${ORCA_JOBS:-5}" -I{} bash -c 'compile {}'
libs=(-l:libboost_{log,log_setup,thread,filesystem,nowide,locale,iostreams,system}.a -ltbb -ltbbmalloc -lcrypto -lpthread)
for program in dump_defs replay operations rules; do
    # Geometry that the configuration code links to but never calls stays unresolved.
    clang++ "$program.o" "${common[@]/%/.o}" -o "$program" -no-pie -Wl,--unresolved-symbols=ignore-all "${libs[@]}" 2>/dev/null
done
