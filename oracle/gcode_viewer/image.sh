#!/usr/bin/env bash
# Same orthographic view as the offscreen Rust example. Write raw RGBA to stdout.
set -euo pipefail
image=${ORCA_REFERENCE_IMAGE:-$(docker images --format '{{.Repository}}:{{.Tag}}' orcaslicer-linux-builder | head -1)}
docker run --rm --memory=4g --label agent.task=gcode-viewer -e EGL_PLATFORM=surfaceless \
    -e LIBGL_ALWAYS_SOFTWARE=1 -e LP_NUM_THREADS=2 \
    -v "$(realpath "$1"):/oracle:ro" -v "$(realpath "$2"):/input.gcode:ro" \
    -v "$HOME/.local/share/orcaslicer-rs/release/squashfs-root/resources:/resources:ro" \
    "$image" /oracle /resources /input.gcode image
