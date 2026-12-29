#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
ref=${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}
test "$(git -C "$ref" rev-parse HEAD)" = 3c88cf761ea11187b6b7fb48b2e0dd85ddf8a49a
tmp=$(mktemp -d "${TMPDIR:-/tmp}/agent-expolygon.XXXXXXXX")
trap 'rm -r -- "$tmp"' EXIT
cp "$ref/src/libslic3r/"ExPolygonsIndex.{cpp,hpp} oracle/utils/expolygon/main.cpp "$tmp"
cat > "$tmp/Polygon.hpp" <<'CPP'
#pragma once
#include <vector>
namespace Slic3r { struct Polygon { std::vector<int> points; }; }
CPP
cat > "$tmp/ExPolygon.hpp" <<'CPP'
#pragma once
#include "Polygon.hpp"
namespace Slic3r {
struct ExPolygon { Polygon contour; std::vector<Polygon> holes; };
using ExPolygons = std::vector<ExPolygon>;
}
CPP
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$tmp/target}
cores=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))')
CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true taskset -c "$cores" cargo build -p orca-geometry --example expolygon_replay
docker run --rm --network none --memory 4g --cpuset-cpus "$cores" --label agent.task=hosts -u "$(id -u):$(id -g)" \
    -v "$PWD:/project:ro" -v "$tmp:/work" -v "$(realpath "$CARGO_TARGET_DIR"):/target:ro" \
    "${ORCA_REFERENCE_IMAGE:-d8122043ec18}" bash -ec 'g++ -O2 -std=c++20 /work/ExPolygonsIndex.cpp /work/main.cpp -o /work/reference
python3 /project/oracle/utils/expolygon/compare.py --reference /work/reference --rust /target/debug/examples/expolygon_replay "$@"' expolygon "$@"
if [[ -e $tmp/fixtures.json ]]; then cp "$tmp/fixtures.json" oracle/utils/expolygon/fixtures.json; fi
