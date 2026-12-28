#!/usr/bin/env bash
# Run from any directory. CLIPPER_REFERENCE points at the OrcaSlicer checkout.
set -euo pipefail
cd "$(dirname "$0")/../.."
ref=${CLIPPER_REFERENCE:-"$HOME/.local/share/orcaslicer-rs/reference"}
lib="$ref/deps_src/clipper2/Clipper2Lib"
work=$(mktemp -d "${TMPDIR:-/tmp}/clipper2.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
cargo build --release -j6 -p orca-clipper2 --example clipper2_replay
replay="${CARGO_TARGET_DIR:-target}/release/examples/clipper2_replay"
for mode in xy z; do
    flags=()
    args=(180000)
    if [[ $mode == z ]]; then
        flags=(-DUSINGZ)
        args=(20000 z)
    fi
    clang++ -O3 -std=c++17 "${flags[@]}" -Ioracle/clipper2 -I"$lib/include" \
        oracle/clipper2/main.cpp "$lib"/src/clipper.*.cpp -o "$work/ref"
    python3 oracle/clipper2/generate.py "${args[@]}" >"$work/input"
    if [[ $mode == xy ]]; then python3 oracle/clipper2/contours.py "${ORCA_SEED:-3}" 10000 >>"$work/input"; fi
    "$work/ref" <"$work/input" >"$work/expected"
    "$replay" <"$work/input" >"$work/actual"
    cmp "$work/expected" "$work/actual"
    echo "$mode $(wc -l <"$work/input") cases, zero mismatches"
done
