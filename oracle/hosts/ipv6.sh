#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0
export ORCA_AGENT_TASK=hosts ORCA_REFERENCE_UTILS=Bonjour
export ORCA_REFERENCE_CORES=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))')
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-hosts-ipv6.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
oracle/reference_program.sh oracle/hosts/ipv6.cpp "$work/reference"
taskset -c "$ORCA_REFERENCE_CORES" cargo build -p orca-hosts --example bonjour_ipv6
unshare -Urn sh -eu -c '
    ip link set lo up
    ip link set lo multicast on
    ip -6 route add local ff02::fb/128 dev lo
    python3 oracle/hosts/ipv6.py "$1" "$2"
' sh "$work/reference" "$CARGO_TARGET_DIR/debug/examples/bonjour_ipv6"
