#!/usr/bin/env bash
# oracle/flush/run.sh [SEED [COUNT]]: compares purge volumes with the C++ code.
set -euo pipefail
here=$(dirname "$(realpath "$0")") root=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
cache=${ORCA_ORACLE_CACHE:-$HOME/.cache/orcaslicer-rs}/flush
mkdir -p "$cache/source"
sed -n '/^std::vector<int> get_min_flush_volumes(/,/^}/p' "$root/reference/src/slic3r/GUI/Plater.cpp" > "$cache/source/min_flush_volumes.inc"
sed -n '/^void RGB2HSV(/,/^}/p' "$root/reference/src/slic3r/Utils/ColorSpaceConvert.cpp" > "$cache/source/rgb2hsv.inc"
cmp -s "$here/main.cpp" "$cache/source/main.cpp" || cp "$here/main.cpp" "$cache/source/"
"$here/../reference_program.sh" "$cache/source/main.cpp" "$cache/main"
"$cache/main" "$root/reference/resources" "${1:-1}" "${2:-200000}" > "$cache/answers.txt"
cd "$here/../.." && cargo run -q --release -p orca-config --example flush_replay -- "$cache/answers.txt"
