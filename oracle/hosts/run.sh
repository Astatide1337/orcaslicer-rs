#!/usr/bin/env bash
# Compare the pinned C++ hosts and Rust against scripted 127.0.0.1 mock printers.
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true TZ=UTC
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-hosts-oracle.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export ORCA_HOSTS_TMP="$work"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
reference="${ORCA_REFERENCE_BUILD:-$HOME/.local/share/orcaslicer-rs/refbuild}"
export ORCA_REFERENCE_BUILD="$reference"
export ORCA_REFERENCE_UTILS='Http PrintHost OctoPrint Moonraker AstroBox Repetier Duet ESP3D Obico FlashAir MKS TCPConsole Bonjour'
export ORCA_REFERENCE_TASK=hosts
oracle/reference_program.sh oracle/hosts/main.cpp "$work/reference-hosts"
cargo build -p orca-hosts --example host_replay
python3 oracle/hosts/compare.py --reference "$work/reference-hosts" \
    --rust "$CARGO_TARGET_DIR/debug/examples/host_replay" "$@"
