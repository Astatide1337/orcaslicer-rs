#!/usr/bin/env bash
# Run the official reference CLI with an isolated home directory.
set -euo pipefail
root=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
HOME=$home XDG_CONFIG_HOME=$home/.config "$root/release/squashfs-root/AppRun" "$@"
