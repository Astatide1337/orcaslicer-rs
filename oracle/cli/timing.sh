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
    local extra=() additional_models=() plate=0
    local settings=(
        --load-settings "$profiles/machine/Bambu Lab X1 Carbon 0.4 nozzle.json;$profiles/process/0.20mm Standard @BBL X1C.json"
        --load-filaments "$profiles/filament/Bambu PLA Basic @BBL X1C.json"
    )
    local model="$ORCA_ROOT/reference/tests/data/20mm_cube.obj"
    case "$mode" in
        repetitions|reexport)
            # Both implementations reopen the same project from the original.
            model="$work/original-archive-3/test.3mf"
            settings=()
            plate=1
            if [[ $mode == reexport ]]; then
                extra=(--export-3mf test.3mf)
            else
                extra=(--repetitions 3)
            fi ;;
        archive) extra=(--export-3mf test.3mf) ;;
        placed)
            # The CLI has no --center switch. Supply a cube already on the bed.
            awk '$1 == "v" { $2 += 110; $3 += 110 } { print }' "$model" >placed.obj
            model=placed.obj
            extra=(--arrange 0 --export-3mf test.3mf) ;;
        combined) extra=(--assemble --export-3mf test.3mf); additional_models=("$ORCA_ROOT/reference/tests/data/20mm_cube.obj") ;;
        clones) extra=(--clone-objects=3) ;;
        merged_clones) extra=(--clone-objects=2,3); additional_models=("$ORCA_ROOT/reference/tests/data/20mm_cube.obj") ;;
        assemble) extra=(--assemble) ;;
        merged) extra=(--assemble); additional_models=("$ORCA_ROOT/reference/tests/data/20mm_cube.obj") ;;
        tools) extra=(--machine-start-gcode $'T1000\nT1000\nT65535'
                      --printer-notes 'PRINTER_VENDOR_PRUSA3D PRINTER_MODEL_XL'
                      --ooze-prevention --preheat-time 30) ;;
        random) extra=(--machine-start-gcode 'G1 X-145 Y{random(-160,-152)} F4800') ;;
        plugin) extra=(--slicing-pipeline-plugin Missing) ;;
        export) mkdir data; extra=(--export-slicedata "$PWD/data") ;;
        reload) extra=(--load-slicedata "$work/$3-export-5/data") ;;
        missing) mkdir empty; extra=(--load-slicedata "$PWD/empty") ;;
    esac
    LD_PRELOAD="$work/clock.so" "$2" "${extra[@]}" --mstpp "$limit" --slice "$plate" --outputdir "$PWD" "${settings[@]}" \
        "$model" "${additional_models[@]}" >run.log 2>&1 || status=$?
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
    if [[ $mode == archive || $mode == reexport || $mode == placed || $mode == combined ]]; then
        python3 - "$work/original-$mode-$limit/test.3mf" "$work/rust-$mode-$limit/test.3mf" <<'PYTHON'
import sys
from zipfile import ZipFile
with ZipFile(sys.argv[1]) as original, ZipFile(sys.argv[2]) as rust:
    if original.namelist() != rust.namelist() or 'Metadata/plate_1.json' not in original.namelist():
        sys.exit('Sliced project entry list differs or lacks first-layer metadata')
    for a, b in zip(original.infolist(), rust.infolist()):
        if original.read(a) != rust.read(b):
            sys.exit('Sliced project payload differs: ' + a.filename)
PYTHON
    fi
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
# Each invalid preheat command is logged, even when two commands are identical.
compare tools 3 0
cmp "$work/original-tools-3/00000.log" "$work/rust-tools-3/00000.log"
test "$(grep -Fxc '> T1000' "$work/original-tools-3/00000.log")" = 2
# The fixed clock also fixes the seed for start-code template expressions.
compare random 3 0
grep -Fxq 'G1 X-145 Y-155 F4800' "$work/original-random-3/plate_1.gcode"
# Compare the actual instance numbers, including every start and stop label.
compare assemble 3 0
compare merged 3 0
# Check first-layer object IDs without renumbering or rewriting any payload.
compare archive 3 0
compare placed 3 0
compare combined 3 0

# Cloning happens between the move out of the reader and the move into the model list.
compare clones 3 0
compare merged_clones 3 0
compare repetitions 3 0
compare reexport 3 0
