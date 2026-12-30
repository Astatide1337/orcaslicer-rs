#!/usr/bin/env bash
# Linux: bash oracle/cli/repair.sh target/release/orca-slicer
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

run() (
    mkdir -p "$1" "$1-home"
    export HOME=$1-home XDG_CONFIG_HOME=$1-home/.config TMPDIR=$1-home
    unset DISPLAY WAYLAND_DISPLAY
    cd "$1"
    LD_PRELOAD="$work/clock.so" "$2" --arrange 0 --repair --export-stl --outputdir "$PWD" "$3" >stdout 2>stderr
    test -s result.json
    test -s "stl/obj_1_${3##*/}.stl"
)

count=0
for model in "$ORCA_ROOT"/reference/tests/data/*.obj; do
    dir=$work/${model##*/}
    run "$dir/ref" "$repo/scripts/reference_slice.sh" "$model"
    run "$dir/rust" "$rust" "$model"
    diff -qr "$dir/ref" "$dir/rust"
    count=$((count + 1))
done
test "$count" -eq 21
echo "$count OBJ repairs matched, including STL bytes and reports"

# The release also bundles closed meshes requiring local self-intersection
# repair. Check every model even when one of the exact comparisons fails.
if [[ ${2:-} == --handy ]]; then
    count=0
    matched=0
    for model in "$ORCA_ROOT"/reference/resources/handy_models/*.drc; do
        dir=$work/${model##*/}
        run "$dir/ref" "$repo/scripts/reference_slice.sh" "$model"
        run "$dir/rust" "$rust" "$model"
        if diff -qr "$dir/ref" "$dir/rust"; then
            matched=$((matched + 1))
        fi
        count=$((count + 1))
    done
    echo "$matched/$count bundled DRC repairs matched"
    test "$count" -eq 9
    test "$matched" -eq "$count"
fi
