#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
tmp=$(mktemp -d "${TMPDIR:-/tmp}/agent-device-oracle.XXXXXXXX")
trap 'rm -r -- "$tmp"' EXIT
mkdir "$tmp/source"
cp oracle/device/{main.cpp,headless.hpp,mapping.hpp,calibration.hpp,preflight.hpp,ams.hpp,ams_replay.inc,rack.hpp,rack_replay.inc,dialogs.hpp} "$tmp/source"
cp "${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}/src/slic3r/GUI/DeviceCore/DevFilaBlackList.h" "$tmp/source"
python3 oracle/device/prepare.py "${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}" "$tmp/source"
export ORCA_AGENT_TASK=${ORCA_AGENT_TASK:-hosts} CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2} CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0
export ORCA_REFERENCE_CORES=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))')
export ORCA_REFERENCE_UTILS=json_diff ORCA_REFERENCE_ORACLE_UNITS='DevBed.cpp DevStorage.cpp DevHMS.cpp DevLamp.cpp DevLampCtrl.cpp Mapping.cpp Calibration.cpp'
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$tmp/target"}
oracle/reference_program.sh "$tmp/source/main.cpp" "$tmp/reference"
taskset -c "$ORCA_REFERENCE_CORES" cargo build -p orca-device --example device_replay
# The C++ executable is linked to libraries in the reference builder image.
image=${ORCA_REFERENCE_IMAGE:-$(docker images --format '{{.Repository}}:{{.Tag}}' orcaslicer-linux-builder | head -1)}
docker run --rm --network none --memory 4g --cpuset-cpus "$ORCA_REFERENCE_CORES" --label "agent.task=$ORCA_AGENT_TASK" \
    -u "$(id -u):$(id -g)" -v "$root:/project:ro" -v "$tmp:/work" \
    -v "$(realpath "$CARGO_TARGET_DIR"):/target:ro" -w /project "$image" \
    python3 oracle/device/compare.py --reference /work/reference --rust /target/debug/examples/device_replay "$@"
if [[ -e $tmp/fixtures.json ]]; then cp "$tmp/fixtures.json" oracle/device/fixtures.json; fi
