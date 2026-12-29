#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export ORCA_AGENT_TASK=sla ORCA_MEMORY=4G
oracle/reference_program.sh oracle/sla/job.cpp "$work/job"
cargo build --release -q -p orca-sla --example sla_statistics
python3 -B oracle/sla/jobs.py "$work" "${1:-575}" "${2:-80}" "${3:-}"
