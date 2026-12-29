#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/agent-creality-cfs.XXXXXXXX")
trap 'rm -r -- "$tmp"' EXIT
mkdir "$tmp/source"
cp oracle/utils/creality/main.cpp "$tmp/source"
python3 - "${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}" "$tmp/source" <<'PY'
from pathlib import Path
import sys
source = (Path(sys.argv[1]) / "src/slic3r/Utils/MoonrakerPrinterAgent.cpp").read_text()
chunks = []
for method in ("safe_json_string", "safe_array_string"):
    start = source.index(f"std::string MoonrakerPrinterAgent::{method}")
    end = source.index("\n}", start) + 2
    chunks.append(source[start:end])
(Path(sys.argv[2]) / "json_access.inc").write_text("namespace Slic3r {\n" + "\n".join(chunks) + "\n}\n")
PY
export ORCA_REFERENCE_IMAGE=${ORCA_REFERENCE_IMAGE:-d8122043ec18}
export ORCA_AGENT_TASK=hosts ORCA_REFERENCE_UTILS=CrealityCfs CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$tmp/target}
oracle/reference_program.sh "$tmp/source/main.cpp" "$tmp/reference"
cargo build -p orca-hosts --example creality_cfs
docker run --rm --network none --memory 4g --cpus 2 --label agent.task=hosts -u "$(id -u):$(id -g)" \
    -v "$PWD:/project:ro" -v "$tmp:/work" -v "$(realpath "$CARGO_TARGET_DIR"):/target:ro" \
    "$ORCA_REFERENCE_IMAGE" python3 /project/oracle/utils/creality/compare.py --reference /work/reference --rust /target/debug/examples/creality_cfs "$@"
if [[ -e $tmp/fixtures.json ]]; then cp "$tmp/fixtures.json" oracle/utils/creality/fixtures.json; fi
