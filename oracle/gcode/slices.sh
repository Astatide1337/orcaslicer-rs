#!/usr/bin/env bash
# Generate seven real files for run.sh in a new, caller-owned scratch directory.
set -euo pipefail
cli=$(realpath "$(dirname "$0")/../../scripts/reference_slice.sh")
profiles=${ORCA_ROOT:-"$HOME/.local/share/orcaslicer-rs"}/reference/resources/profiles/BBL
mkdir "${1:?specify a new scratch directory}"
cd "$1"
export TMPDIR=$PWD
python3 - <<'PY'
import math
import struct

def point(i, z):
    a = i * math.tau / 128
    return (15 * math.cos(a), 15 * math.sin(a), z)

with open("disc.stl", "wb") as mesh:
    mesh.write(struct.pack("<80xI", 512))
    for i in range(128):
        a, b, c, d = point(i, 0), point(i+1, 0), point(i+1, 5), point(i, 5)
        for u, v, w in [(a, b, c), (a, c, d), ((0, 0, 0), b, a), ((0, 0, 5), d, c)]:
            mesh.write(struct.pack("<12x9f2x", *u, *v, *w))
PY
cp disc.stl second.stl
cat >absolute.json <<'JSON'
{"type":"machine","name":"Absolute","from":"user","use_relative_e_distances":"0","printer_model":"Absolute","printer_variant":"0.4","nozzle_diameter":["0.4"]}
JSON
machine="$profiles/machine/Bambu Lab X1 Carbon 0.4 nozzle.json"
filament="$profiles/filament/Bambu PLA Basic @BBL X1C.json"
slice_disc() {
    local name=$1
    shift
    mkdir "$name"
    "$cli" --slice 0 --outputdir "$PWD/$name" "$@" "$PWD/disc.stl"
    test -s "$name/plate_1.gcode"
}
slice_disc slice --layer-change-gcode 'G92 E0'
for flavor in marlin marlin2 klipper; do
    slice_disc "$flavor" --layer-change-gcode 'G92 E0' --gcode-flavor "$flavor" \
        --enable-arc-fitting enabled --spiral-mode --wall-loops 1 --top-shell-layers 0 --sparse-infill-density 0%
done
slice_disc absolute --load-settings "$PWD/absolute.json" --enable-arc-fitting enabled
slice_disc bambu --load-settings "$machine" --enable-arc-fitting enabled
slice_disc multi --load-settings "$machine" --enable-arc-fitting enabled \
    --load-filaments "$filament;$filament" --load-filament-ids "1,2" "$PWD/second.stl"
