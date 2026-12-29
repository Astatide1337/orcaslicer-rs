#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-cloud-oracle.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
mkdir "$work/source"
cp oracle/cloud/main.cpp "$work/source"
python3 oracle/cloud/prepare.py "${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}" "$work/source"
export ORCA_AGENT_TASK=cloud ORCA_REFERENCE_UTILS=Http ORCA_REFERENCE_IMAGE=${ORCA_REFERENCE_IMAGE:-d8122043ec18}
export ORCA_REFERENCE_CORES=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))')
export CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$work/target"}
oracle/reference_program.sh "$work/source/main.cpp" "$work/reference"
taskset -c "$ORCA_REFERENCE_CORES" cargo build -p orca-cloud --example cloud_replay
docker run --rm --network none --memory 4g --cpuset-cpus "$ORCA_REFERENCE_CORES" --label agent.task=cloud     -u "$(id -u):$(id -g)" -v "$PWD:/project:ro" -v "$work:/work"     -v "$(realpath "$CARGO_TARGET_DIR"):/target:ro" -w /project "$ORCA_REFERENCE_IMAGE"     python3 oracle/cloud/compare.py --reference /work/reference --rust /target/debug/examples/cloud_replay "$@"
if [[ -e $work/fixtures.json ]]; then cp "$work/fixtures.json" oracle/cloud/fixtures.json; fi
