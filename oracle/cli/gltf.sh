#!/usr/bin/env bash
# Linux: bash oracle/cli/gltf.sh target/release/orca-slicer
# Compare all files, including the time fields, under a shared fixed wall clock.
set -euo pipefail
rust=$(realpath "${1:?Rust executable required}")
repo=$(cd "$(dirname "$0")/../.." && pwd)
export ORCA_ROOT=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cc -shared -fPIC -x c -o "$work/clock.so" - <<'C'
#define _GNU_SOURCE
#include <time.h>
#include <sys/syscall.h>
#include <unistd.h>
time_t time(time_t *out) {
    time_t now = 1798603200;
    if (out) *out = now;
    return now;
}
int clock_gettime(clockid_t id, struct timespec *ts) {
    if (id != CLOCK_REALTIME) return syscall(SYS_clock_gettime, id, ts);
    *ts = (struct timespec){time(NULL), 0};
    return 0;
}
C

fixtures=$ORCA_ROOT/refbuild/deps/build/dep_Assimp-prefix/src/dep_Assimp/test/models/glTF2
run() (
    local out=$1 exe=$2 model=$3 faces=$4 status=0
    mkdir -p "$out" "$out-home"
    export HOME=$out-home XDG_CONFIG_HOME=$out-home/.config TMPDIR=$out-home
    unset DISPLAY WAYLAND_DISPLAY
    cd "$out"
    LD_PRELOAD="$work/clock.so" "$exe" --arrange 0 --export-stl --outputdir "$PWD" "$model" >stdout 2>stderr || status=$?
    test -s result.json
    if ((faces)); then
        test "$status" -eq 0
        test "$(stat -c %s "stl/obj_1_${model##*/}.stl")" -eq "$((84 + 50 * faces))"
    else
        test "$status" -eq 250
        test -s 00000.log
        test ! -e "stl/obj_1_${model##*/}.stl"
    fi
)
count=0
for model in "$fixtures"/wrongTypes/*.gltf "$fixtures"/IndexOutOfRange/*.gltf "$fixtures"/IncorrectVertexArrays/Cube.gltf; do
    case ${model##*/} in
        Cube.gltf) faces=46 ;;
        IndexOutOfRange.gltf) faces=11 ;;
        *) faces=0 ;;
    esac
    test -s "$model"
    dir=$work/$count
    run "$dir/ref" "$repo/scripts/reference_slice.sh" "$model" "$faces"
    run "$dir/rust" "$rust" "$model" "$faces"
    diff -qr "$dir/ref" "$dir/rust"
    count=$((count + 1))
done
test "$count" -eq 9
echo "$count glTF imports matched, including reports, diagnostics and STL bytes"
