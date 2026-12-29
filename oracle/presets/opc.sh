#!/usr/bin/env bash
# Compare the two readers on both formats and the two writers byte for byte.
set -euo pipefail
root=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
src=$root/reference/resources/profiles
release=$root/release/squashfs-root/resources/profiles
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [[ -z ${ORCA_PRESETS_ORACLE:-} ]]; then
    oracle/reference_program.sh oracle/presets/main.cpp "$tmp/main"
fi
cpp=${ORCA_PRESETS_ORACLE:-$tmp/main}
rust=target/release/examples/presets_replay
cargo build -j"${CARGO_BUILD_JOBS:-3}" --release --example presets_replay
ulimit -v 4000000
export HOME=$tmp
vendors=()
for path in "$release"/*.opc; do
    file=${path##*/}
    vendors+=("${file%.opc}")
done
run() {
    "$1" "$tmp" "$tmp/$2" "$3" "${vendors[@]}" </dev/null
    cmp "$tmp/reference" "$tmp/$2"
}
"$cpp" "$tmp" "$tmp/reference" "$src" "${vendors[@]}" </dev/null
OPC=1 run "$cpp" shipped "$release"
GENERATE_OPC=$tmp/generated run "$rust" json "$src"
for id in "${vendors[@]}"; do
    cmp "$release/$id.opc" "$tmp/generated/$id.opc"
done
run "$rust" cached "$release"
OPC=1 run "$cpp" reread "$tmp/generated"
echo "${#vendors[@]} vendors, $(($(wc -l <"$tmp/reference") - ${#vendors[@]})) presets"
