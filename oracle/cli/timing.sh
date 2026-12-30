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
    // Cache files are written after G-code export but before the plate timer stops.
    if (access("data/1", F_OK) == 0) now += 2;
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
    local extra=() additional_models=()
    case "$mode" in
        assemble) extra=(--assemble) ;;
        merged) extra=(--assemble); additional_models=("$ORCA_ROOT/reference/tests/data/20mm_cube.obj") ;;
        plugin) extra=(--slicing-pipeline-plugin Missing) ;;
        export) mkdir data; extra=(--export-slicedata "$PWD/data") ;;
        reload) extra=(--load-slicedata "$work/$3-export-5/data") ;;
        missing) mkdir empty; extra=(--load-slicedata "$PWD/empty") ;;
    esac
    LD_PRELOAD="$work/clock.so" "$2" "${extra[@]}" --mstpp "$limit" --slice 0 --outputdir "$PWD" \
        --load-settings "$profiles/machine/Bambu Lab X1 Carbon 0.4 nozzle.json;$profiles/process/0.20mm Standard @BBL X1C.json" \
        --load-filaments "$profiles/filament/Bambu PLA Basic @BBL X1C.json" \
        "$ORCA_ROOT/reference/tests/data/20mm_cube.obj" "${additional_models[@]}" >run.log 2>&1 || status=$?
    if [[ $status != "$expected" ]]; then
        cat run.log >&2
        echo "$1 returned $status, expected $expected" >&2
        exit 1
    fi
)

compare() {
    local mode=$1 limit=$2 expected=$3
    run "original-$mode-$limit" "$repo/scripts/reference_slice.sh" original
    run "rust-$mode-$limit" "$rust" rust
    for file in result.json plate_1.gcode; do
        cmp "$work/original-$mode-$limit/$file" "$work/rust-$mode-$limit/$file"
    done
    if [[ $mode == plugin ]]; then
        grep -Fxq "; slicing_pipeline_plugin = Missing" "$work/original-$mode-$limit/plate_1.gcode"
    fi
    if [[ $mode == export ]]; then
        grep -q '"sliced_time": 5,' "$work/original-$mode-$limit/result.json"
        grep -q '"sliced_time_with_cache": 3,' "$work/original-$mode-$limit/result.json"
    fi
    echo "$mode --mstpp $limit matched exit $expected, report and G-code"
}

# The CLI returns -58 (198 on Linux) only when a nonzero limit is exceeded.
compare plain 2 198
compare plain 3 0
compare plain 0 0
compare plain -1 198
compare export 5 0
compare export 4 198
compare reload 3 0
compare missing 3 0
compare plugin 3 0
# Compare the actual instance numbers, including every start and stop label.
compare assemble 3 0
compare merged 3 0
