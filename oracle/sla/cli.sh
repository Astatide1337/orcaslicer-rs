#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
repo=$PWD
root=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
model=$root/reference/resources/calib/temperature_tower/belt_temp_provino_unit.stl
cargo build -q --release -p orca-cli
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
unset DISPLAY WAYLAND_DISPLAY
for program in "$repo/scripts/reference_slice.sh" "$repo/target/release/orca-slicer"; do
    dir=$work/$(basename "$program")
    mkdir "$dir"
    (
        cd "$dir"
        export ORCA_ROOT="$root" HOME="$dir" XDG_CONFIG_HOME="$dir/.config"
        status=0
        "$program" --slice 0 --printer-technology=SLA --outputdir "$dir" "$model" >log 2>&1 || status=$?
        echo "$status" >exit
        test "$status" -ne 0
        test ! -e plate_1.gcode
    )
done
for file in result.json exit log; do
    cmp "$work/reference_slice.sh/$file" "$work/orca-slicer/$file"
done
echo "SLA refusal identical (exit $(cat "$work/orca-slicer/exit"), log and result.json)"
