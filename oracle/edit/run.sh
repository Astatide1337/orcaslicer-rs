#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ ${1:-} == --broken ]]; then
    export ORCA_AGENT_TASK=mesh-repair
    work=$(mktemp -d "${TMPDIR:-/tmp}/repair.XXXXXXXX")
    trap 'rm -rf "$work"' EXIT
    oracle/reference_program.sh oracle/edit/repair.cpp "$work/repair"
    cargo build --release -p orca-edit --example repair_replay
    python3 oracle/edit/broken.py "$work/repair" "${CARGO_TARGET_DIR:-target}/release/examples/repair_replay" "${2:-491}" "${3:-20}"
    exit
fi
export ORCA_AGENT_TASK=edit ORCA_MEMORY=4G
work=$(mktemp -d "${TMPDIR:-/tmp}/edit.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/edit/cut.cpp "$work/cut"
python3 oracle/edit/connector_source.py "$work/connector.cpp"
oracle/reference_program.sh "$work/connector.cpp" "$work/connector"
python3 oracle/edit/paint_source.py "$work/brush.cpp"
oracle/reference_program.sh "$work/brush.cpp" "$work/brush"
for tool in simplify layout repair boolean measure planes emboss texture adjust adaptive; do
    oracle/reference_program.sh "oracle/edit/$tool.cpp" "$work/$tool"
done
python3 oracle/edit/palette_source.py "$work/palette.cpp"
oracle/reference_program.sh "$work/palette.cpp" "$work/palette"
cargo build --release -p orca-edit --examples
for tool in cut connector brush simplify layout repair boolean measure planes emboss texture adjust adaptive; do
    python3 oracle/edit/compare.py "$work" "${1:-491}" "${2:-1000}" "$tool"
done
python3 oracle/edit/compare.py "$work" "${1:-491}" 24 palette
