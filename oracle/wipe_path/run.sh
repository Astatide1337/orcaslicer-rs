#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
unit=wipe_path
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
oracle/reference_program.sh "oracle/$unit/main.cpp" "$work/ref"
cargo build --release -j3 --example "$unit"
ulimit -v 4000000
python3 "oracle/$unit/cases.py" "${1:-317}" "${2:-5000}" > "$work/input"
time "$work/ref" < "$work/input" > "$work/expected"
time "${CARGO_TARGET_DIR:-target}/release/examples/$unit" < "$work/input" > "$work/result"
cmp "$work/expected" "$work/result"
wc -l "$work/result"
