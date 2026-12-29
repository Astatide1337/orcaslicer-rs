#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/../.."
export ORCA_AGENT_TASK=formats
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
sed 's/docker run --rm/docker run --rm --memory=4g --cpus=2/' oracle/reference_program.sh > "$dir/build.sh"
bash "$dir/build.sh" oracle/occt/main.cpp "$1"
