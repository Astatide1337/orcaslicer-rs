#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
ref=${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}
test "$(git -C "$ref" rev-parse HEAD)" = 3c88cf761ea11187b6b7fb48b2e0dd85ddf8a49a
tmp=$(mktemp -d "${TMPDIR:-/tmp}/agent-platform.XXXXXXXX")
trap 'rm -r -- "$tmp"' EXIT
mkdir "$tmp/source"
# Substitute only fixture paths and disable the companion Boost log sink.
sed 's|/proc/version|proc-version|;s|/run/WSL|run-wsl|;s|#include <boost/log/trivial.hpp>|#include <iostream>\n#define BOOST_LOG_TRIVIAL(level) if (false) std::cerr|' \
    "$ref/src/libslic3r/Platform.cpp" > "$tmp/source/Platform.cpp"
cp "$ref/src/libslic3r/Platform.hpp" "$tmp/source"
cp oracle/utils/platform/main.cpp "$tmp/source"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$tmp/target}
CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true cargo build -p orca-config --example platform_replay
cores=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))')
export ORCA_REFERENCE_CORES="$cores"
export ORCA_REFERENCE_IMAGE=${ORCA_REFERENCE_IMAGE:-d8122043ec18}
ORCA_AGENT_TASK=hosts ORCA_REFERENCE_UTILS=Http ORCA_REFERENCE_ORACLE_UNITS=Platform.cpp \
    oracle/reference_program.sh "$tmp/source/main.cpp" "$tmp/reference"
docker run --rm --network none --memory 4g --cpuset-cpus "$cores" --label agent.task=hosts -u "$(id -u):$(id -g)" \
    -v "$PWD:/project:ro" -v "$tmp:/work" -v "$(realpath "$CARGO_TARGET_DIR"):/target:ro" \
    "$ORCA_REFERENCE_IMAGE" python3 /project/oracle/utils/platform/compare.py --reference /work/reference \
    --rust /target/debug/examples/platform_replay "$@"
if [[ -e $tmp/fixtures.json ]]; then cp "$tmp/fixtures.json" oracle/utils/platform/fixtures.json; fi
