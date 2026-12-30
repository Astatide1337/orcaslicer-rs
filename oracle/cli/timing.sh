#!/usr/bin/env bash
# Linux: bash oracle/cli/timing.sh target/release/orca-slicer
# Step UTC by three seconds on publication of the G-code. The final
# project export phase must not charge that interval a second time.
set -euo pipefail
rust=$(realpath "${1:?Rust executable required}")
repo=$(cd "$(dirname "$0")/../.." && pwd)
export ORCA_ROOT=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
profiles="$ORCA_ROOT/reference/resources/profiles/BBL"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cc -shared -fPIC -x c -o "$work/clock.so" - <<'C'
#define _GNU_SOURCE
#include <time.h>
#include <sys/syscall.h>
#include <unistd.h>

time_t time(time_t *out) {
    time_t now = 1798603200 + (access("plate_1.gcode", F_OK) == 0 ? 3 : 0);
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
    mkdir "$work/$1"
    cd "$work/$1"
    unset DISPLAY WAYLAND_DISPLAY
    export HOME=$PWD XDG_CONFIG_HOME=$PWD/.config TMPDIR=$PWD
    status=0
    LD_PRELOAD="$work/clock.so" "$2" --mstpp "$limit" --slice 0 --outputdir "$PWD" \
        --load-settings "$profiles/machine/Bambu Lab X1 Carbon 0.4 nozzle.json;$profiles/process/0.20mm Standard @BBL X1C.json" \
        --load-filaments "$profiles/filament/Bambu PLA Basic @BBL X1C.json" \
        "$ORCA_ROOT/reference/tests/data/20mm_cube.obj" >run.log 2>&1 || status=$?
    if [[ $status != "$expected" ]]; then
        cat run.log >&2
        echo "$1 returned $status, expected $expected" >&2
        exit 1
    fi
)

for limit in 2 3 0 -1; do
    expected=0
    if (( limit != 0 && limit < 3 )); then expected=198; fi # CLI -58
    run "original-$limit" "$repo/scripts/reference_slice.sh"
    run "rust-$limit" "$rust"
    for file in result.json plate_1.gcode; do
        cmp "$work/original-$limit/$file" "$work/rust-$limit/$file"
    done
    echo "Three-second slice with --mstpp $limit matched exit $expected, report and G-code"
done
