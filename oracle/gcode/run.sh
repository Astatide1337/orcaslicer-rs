#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/gcode
oracle/reference_program.sh oracle/gcode/main.cpp "$work/reference"
oracle/reference_program.sh oracle/gcode/writer.cpp "$work/writer"
oracle/reference_program.sh oracle/gcode/filters.cpp "$work/filters"
oracle/reference_program.sh oracle/gcode/geometry.cpp "$work/geometry"
oracle/reference_program.sh oracle/gcode/statistics.cpp "$work/stats"
oracle/reference_program.sh oracle/gcode/planner.cpp "$work/planner"
oracle/reference_program.sh oracle/gcode/processor.cpp "$work/processor"
oracle/reference_program.sh oracle/gcode/export.cpp "$work/export"
oracle/reference_program.sh oracle/gcode/conflict.cpp "$work/conflict"
oracle/reference_program.sh oracle/gcode/timelapse.cpp "$work/timelapse"
resources=${ORCA_ROOT:-"$HOME/.local/share/orcaslicer-rs"}/reference/resources
cargo build -q -p orca-gcode --examples
if [[ ${1:-} == generate ]]; then
    python3 oracle/gcode/conflict.py 16 >oracle/gcode/conflict.txt
    python3 oracle/gcode/timelapse.py 16 >oracle/gcode/timelapse.txt
    "$work/conflict" <oracle/gcode/conflict.txt >oracle/gcode/conflict.out
    "$work/timelapse" <oracle/gcode/timelapse.txt >oracle/gcode/timelapse.out
    "$work/processor" 1 "$resources" <oracle/gcode/motion.txt >oracle/gcode/motion.out
    "$work/processor" 1 "$resources" <oracle/gcode/commands.txt >oracle/gcode/commands.out
    "$work/processor" 1 "$resources" <oracle/gcode/virtual.txt >oracle/gcode/virtual.out
    "$work/processor" 1 "$resources" bbl multi elegoo <oracle/gcode/elegoo.txt >oracle/gcode/elegoo.out
    "$work/processor" 1 "$resources" bbl multi rack <oracle/gcode/nozzles.txt >oracle/gcode/nozzles.out
    "$work/export" "$resources" "$work/post.gcode" 0 <oracle/gcode/export.txt >oracle/gcode/export.out
    "$work/export" "$resources" "$work/post.gcode" 8 <oracle/gcode/heaters.txt >oracle/gcode/heaters.out
    "$work/export" "$resources" "$work/post.gcode" 16 <oracle/gcode/preheat.txt >oracle/gcode/preheat.out
    python3 oracle/gcode/planner.py 8 >oracle/gcode/planner.txt
    "$work/planner" <oracle/gcode/planner.txt >oracle/gcode/planner.out
    python3 oracle/gcode/pa.py 25 >oracle/gcode/pa.txt
    "$work/filters" pa 0 <oracle/gcode/pa.txt >oracle/gcode/pa.out
    "$work/filters" reader 1 <oracle/gcode/layers.txt >oracle/gcode/reader.txt
    "$work/filters" spiral 7 <oracle/gcode/layers.txt >oracle/gcode/spiral.txt
    python3 oracle/gcode/tags.py <oracle/gcode/layers.txt >oracle/gcode/tagged.txt
    "$work/filters" fan 7 <oracle/gcode/tagged.txt >oracle/gcode/fan.txt
    "$work/filters" adaptive 1 <oracle/gcode/tagged.txt >oracle/gcode/adaptive.txt
    python3 oracle/gcode/speed.py <oracle/gcode/layers.txt >oracle/gcode/speed.txt
    "$work/filters" pressure 1 <oracle/gcode/speed.txt >oracle/gcode/pressure.txt
    "$work/filters" cooling 3 <oracle/gcode/speed.txt >oracle/gcode/cooling.txt
    python3 oracle/gcode/geometry.py 20 >oracle/gcode/geometry.txt
    "$work/geometry" <oracle/gcode/geometry.txt >oracle/gcode/geometry.out
    "$work/stats" oracle/gcode/layers.txt oracle/gcode/stats.txt oracle/gcode/stats.json "$resources" oracle/gcode/thumbnail.json
    shift
    python3 oracle/gcode/writer.py 35 2 >oracle/gcode/writer.txt
    "$work/writer" <oracle/gcode/writer.txt >oracle/gcode/writer.gcode
    python3 oracle/gcode/cases.py 64 >oracle/gcode/input.txt
    "$work/reference" <oracle/gcode/input.txt >oracle/gcode/output.txt
fi
ulimit -v 1048576
python3 oracle/gcode/cases.py 10000 >"$work/input"
"$work/reference" <"$work/input" >"$work/expected"
"${CARGO_TARGET_DIR:-target}/debug/examples/gcode_replay" <"$work/input" >"$work/actual"
cmp "$work/expected" "$work/actual"
wc -l "$work/actual"
python3 oracle/gcode/writer.py 500 16 >"$work/calls"
"$work/writer" <"$work/calls" >"$work/cpp.gcode"
"${CARGO_TARGET_DIR:-target}/debug/examples/writer_replay" <"$work/calls" >"$work/rust.gcode"
cmp "$work/cpp.gcode" "$work/rust.gcode"
wc -c "$work/rust.gcode"
compare_filter() {
    "$work/filters" "$1" "$2" <"$3" >"$work/expected"
    "${CARGO_TARGET_DIR:-target}/debug/examples/filters_replay" "$1" "$2" <"$3" >"$work/actual"
    cmp "$work/expected" "$work/actual"
}
python3 oracle/gcode/pa.py 5000 >"$work/models"
compare_filter pa 0 "$work/models"
for file in oracle/gcode/layers.txt "$@"; do
    echo "$file"
    "$work/stats" "$file" "$work/stats.in" "$work/stats.json" "$resources"
    "${CARGO_TARGET_DIR:-target}/debug/examples/statistics_replay" <"$work/stats.in" >"$work/actual"
    cmp "$work/stats.json" "$work/actual"
    python3 oracle/gcode/mutate.py <"$file" >"$work/mutated"
    printer=()
    if grep -q '^; printer_model = Bambu Lab' "$file"; then
        printer+=(bbl)
        if grep -q '^; filament_diameter = 1.75,1.75' "$file"; then printer+=(multi); fi
    fi
    for input in "$file" "$work/mutated"; do
        "$work/processor" file "$resources" "$input" >"$work/expected"
        "${CARGO_TARGET_DIR:-target}/debug/examples/processor_replay" file "$input" >"$work/actual"
        cmp "$work/expected" "$work/actual"
        for flags in 0 1 2 3 4; do
            "$work/export" "$resources" "$work/post.gcode" "$flags" <"$input" >"$work/expected"
            "${CARGO_TARGET_DIR:-target}/debug/examples/export_replay" "$flags" <"$input" >"$work/actual"
            cmp "$work/expected" "$work/actual"
        done
        for flavor in {0..12}; do
            "$work/processor" "$flavor" "$resources" "${printer[@]}" <"$input" >"$work/expected"
            "${CARGO_TARGET_DIR:-target}/debug/examples/processor_replay" "$flavor" "${printer[@]}" <"$input" >"$work/actual"
            cmp "$work/expected" "$work/actual"
        done
        python3 oracle/gcode/speed.py <"$input" >"$work/speed"
        for flags in 0 1 3 7; do
            compare_filter pressure "$flags" "$work/speed"
            compare_filter cooling "$flags" "$work/speed"
        done
        python3 oracle/gcode/tags.py <"$input" >"$work/tagged"
        for flags in 0 1 2 3 4 5 6 7; do
            compare_filter fan "$flags" "$work/tagged"
        done
        compare_filter adaptive 0 "$work/tagged"
        compare_filter adaptive 1 "$work/tagged"
        for flags in 0 1 3 7; do
            compare_filter reader "$flags" "$input"
            compare_filter spiral "$flags" "$input"
        done
    done
done
python3 oracle/gcode/geometry.py 10000 >"$work/paths"
"$work/geometry" <"$work/paths" >"$work/expected"
"${CARGO_TARGET_DIR:-target}/debug/examples/filters_replay" geometry 0 <"$work/paths" >"$work/actual"
cmp "$work/expected" "$work/actual"
python3 oracle/gcode/planner.py 5000 >"$work/plans"
"$work/planner" <"$work/plans" >"$work/expected"
"${CARGO_TARGET_DIR:-target}/debug/examples/planner_replay" <"$work/plans" >"$work/actual"
cmp "$work/expected" "$work/actual"
python3 oracle/gcode/conflict.py 10000 >"$work/lines"
"$work/conflict" <"$work/lines" >"$work/expected"
"${CARGO_TARGET_DIR:-target}/debug/examples/conflict_replay" <"$work/lines" >"$work/actual"
cmp "$work/expected" "$work/actual"
python3 oracle/gcode/timelapse.py 5000 >"$work/lines"
"$work/timelapse" <"$work/lines" >"$work/expected"
"${CARGO_TARGET_DIR:-target}/debug/examples/timelapse_replay" <"$work/lines" >"$work/actual"
cmp "$work/expected" "$work/actual"
for flavor in {0..12}; do
    for mode in commands virtual elegoo nozzles; do
        args=()
        if [[ $mode == elegoo ]]; then args=(bbl multi elegoo); fi
        if [[ $mode == nozzles ]]; then args=(bbl multi rack); fi
        "$work/processor" "$flavor" "$resources" "${args[@]}" <"oracle/gcode/$mode.txt" >"$work/expected"
        "${CARGO_TARGET_DIR:-target}/debug/examples/processor_replay" "$flavor" "${args[@]}" <"oracle/gcode/$mode.txt" >"$work/actual"
        cmp "$work/expected" "$work/actual"
    done
done
for file in oracle/gcode/{heaters,preheat,export}.txt; do
    for flags in 8 9 10 12 16; do
        "$work/export" "$resources" "$work/post.gcode" "$flags" <"$file" >"$work/expected"
        "${CARGO_TARGET_DIR:-target}/debug/examples/export_replay" "$flags" <"$file" >"$work/actual"
        cmp "$work/expected" "$work/actual"
    done
done
for seed in $(seq "${ORCA_SEED:-535}" $((${ORCA_SEED:-535} + 9))); do
    python3 oracle/gcode/commands.py "$seed" >"$work/commands"
    for flavor in {0..12}; do
        "$work/processor" "$flavor" "$resources" <"$work/commands" >"$work/expected"
        "${CARGO_TARGET_DIR:-target}/debug/examples/processor_replay" "$flavor" <"$work/commands" >"$work/actual"
        cmp "$work/expected" "$work/actual"
    done
done
