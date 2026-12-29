#!/usr/bin/env bash
# Reuse the project model dump and upstream test link flags.
set -euo pipefail
cd "$(dirname "$0")/../.."
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp oracle/formats/paint.hpp "$dir"
{ echo '#define FORMATS'; cat oracle/project/main.cpp; } > "$dir/main.cpp"
export ORCA_AGENT_TASK=formats
sed 's/docker run --rm/docker run --rm --memory=4g --cpus=2/' oracle/reference_program.sh > "$dir/build.sh"
bash "$dir/build.sh" "$dir/main.cpp" "$1"
