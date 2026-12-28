#!/usr/bin/env bash
# Export the actual Print geometry and answers, then replay the same views in Rust.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/brim
oracle/reference_program.sh oracle/brim/main.cpp "$work/reference"
cargo build -q --release --example brim_replay
ulimit -v 4000000
python3 oracle/brim/cases.py "${1:-1}" "${CASES:-500}" >"$work/plates"
"$work/reference" <"$work/plates" >"$work/answers"
"${CARGO_TARGET_DIR:-target}/release/examples/brim_replay" <"$work/answers"
