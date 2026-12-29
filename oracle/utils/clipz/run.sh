#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/agent-clipz.XXXXXXXX")
trap 'rm -r -- "$tmp"' EXIT
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$tmp/target}
cores=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))')
export ORCA_REFERENCE_CORES="$cores" ORCA_AGENT_TASK=hosts ORCA_REFERENCE_IMAGE=${ORCA_REFERENCE_IMAGE:-d8122043ec18}
CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true taskset -c "$cores" cargo build -p orca-geometry --example clip_z_replay
oracle/reference_program.sh oracle/utils/clipz/main.cpp "$tmp/reference"
docker run --rm --network none --memory 4g --cpuset-cpus "$cores" --label agent.task=hosts -u "$(id -u):$(id -g)" \
    -v "$PWD:/project:ro" -v "$tmp:/work" -v "$(realpath "$CARGO_TARGET_DIR"):/target:ro" \
    "$ORCA_REFERENCE_IMAGE" python3 /project/oracle/utils/clipz/compare.py --reference /work/reference \
    --rust /target/debug/examples/clip_z_replay "$@"
if [[ -e $tmp/fixtures.json ]]; then cp "$tmp/fixtures.json" oracle/utils/clipz/fixtures.json; fi
