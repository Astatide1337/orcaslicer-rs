#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export ORCA_AGENT_TASK=edit ORCA_MEMORY=4G
work=$(mktemp -d "${TMPDIR:-/tmp}/edit.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/edit/cut.cpp "$work/cut"
cargo build --release -p orca-edit --example cut_replay
python3 oracle/edit/compare.py "$work" "${1:-491}" "${2:-1000}"
